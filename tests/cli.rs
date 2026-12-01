//! Integration tests that run the built binary end-to-end against sample
//! spreadsheets under tests/fixtures/, checking both successful parsing and
//! the error-handling paths (missing file, bad format, malformed arguments).

use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_spread-cli"))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn run(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("failed to run spread-cli binary")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

/// Parses `-r -l` (rows only, JSON-lines) output into one JSON value per row.
fn parse_jsonl_rows(text: &str) -> Vec<serde_json::Value> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("invalid JSON line {:?}: {}", l, e)))
        .collect()
}

// --- error handling ---

#[test]
fn missing_file_reports_clear_error_and_exit_code() {
    let out = run(&["./does-not-exist.xlsx"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout(&out).is_empty(), "stdout should be empty on error");
    assert!(
        stderr(&out).contains("file not found"),
        "expected a 'file not found' message, got: {}",
        stderr(&out)
    );
}

#[test]
fn incompatible_format_reports_clear_error() {
    let path = fixture("not_a_spreadsheet.txt");
    let out = run(&[path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("incompatible file format"),
        "expected an 'incompatible file format' message, got: {}",
        stderr(&out)
    );
}

#[test]
fn corrupt_workbook_reports_clear_error() {
    let path = fixture("corrupt.xlsx");
    let out = run(&[path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("could not open the workbook"),
        "expected a 'could not open the workbook' message, got: {}",
        stderr(&out)
    );
}

#[test]
fn directory_path_reports_clear_error() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let out = run(&[dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("directory"), "got: {}", stderr(&out));
}

#[test]
fn no_path_shows_help() {
    // Bare invocation, or flags without a target file, isn't an error -- there's nothing
    // useful to run, so show help instead of a terse usage error.
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("Usage: spread-cli"), "got: {}", stdout(&out));

    // same for flags with no path
    let out = run(&["-p", "-j"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("Usage: spread-cli"), "got: {}", stdout(&out));
}

#[test]
fn bad_keys_integer_default_reports_error_without_panicking() {
    let path = fixture("products.xlsx");
    let out = run(&["-k", "qty|i|notanumber", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        !stderr(&out).contains("panicked"),
        "must not panic on bad --keys input, got: {}",
        stderr(&out)
    );
    assert!(
        stderr(&out).contains("not a valid integer default"),
        "got: {}",
        stderr(&out)
    );
}

// --- successful parsing ---

#[test]
fn parses_basic_xlsx_rows() {
    let path = fixture("products.xlsx");
    let out = run(&["-l", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["sku"], "SKU001");
    assert_eq!(rows[0]["name"], "Widget");
    assert_eq!(rows[0]["price"], 9.99);
    assert_eq!(rows[0]["in_stock"], true);
    assert_eq!(rows[2]["sku"], "SKU003");
    assert_eq!(rows[2]["in_stock"], false);
}

#[test]
fn parses_xlsm_same_as_xlsx() {
    // Regression: .xlsm (macro-enabled) files were rejected by our own extension check
    // before ever reaching calamine, even though calamine reads .xlsm through the exact
    // same Xlsx reader as .xlsx and has always supported it.
    let path = fixture("products.xlsm");
    let out = run(&["-l", path.to_str().unwrap()]);
    assert!(out.status.success(), "got: {}", stderr(&out));
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["sku"], "SKU001");
}

#[test]
fn max_flag_limits_row_count() {
    let path = fixture("products.xlsx");
    let out = run(&["-l", "-m", "1", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["sku"], "SKU001");
}

#[test]
fn keys_flag_renames_columns_by_source_key() {
    let path = fixture("products.xlsx");
    let out = run(&["-l", "-k", "sku:product_code,name:product_name", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["product_code"], "SKU001");
    assert_eq!(rows[0]["product_name"], "Widget");
    // untouched columns keep their auto-detected header names
    assert_eq!(rows[0]["price"], 9.99);
}

#[test]
fn keys_flag_overrides_one_field_out_of_many_without_padding() {
    // the whole point of source-key matching: override a single field out of many,
    // without needing empty placeholder entries for the columns ahead of it.
    let path = fixture("products.xlsx");
    let out = run(&["-l", "-k", "qty:quantity|integer", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows[0]["quantity"], 100);
    assert!(rows[0].get("qty").is_none());
    // everything else is untouched
    assert_eq!(rows[0]["sku"], "SKU001");
    assert_eq!(rows[0]["price"], 9.99);
}

#[test]
fn keys_flag_format_only_override_keeps_natural_name() {
    // omitting ":new_key" before the "|" means "keep the natural name, just change the format"
    let path = fixture("products.csv");
    let out = run(&["-l", "-k", "qty|boolean", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows[0]["qty"], true); // 100 -> truthy
    assert_eq!(rows[2]["qty"], false); // 0 -> falsy
    assert!(rows[0].get("quantity").is_none());
}

#[test]
fn keys_flag_unmatched_source_key_is_silently_ignored() {
    let path = fixture("products.xlsx");
    let out = run(&["-l", "-k", "nonexistent_field:renamed", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 3);
    // no error, no warning -- just a no-op
    assert!(stderr(&out).is_empty());
    assert_eq!(rows[0]["sku"], "SKU001");
}

#[test]
fn keys_flag_compound_entries_mix_rename_and_format_only() {
    // A single --keys value can mix "source_key:new_key|format" entries with plain
    // "source_key:new_key" (rename only, no format) entries in the same comma list.
    let path = fixture("products.xlsx");
    let out = run(&["-l", "-k", "qty:quantity|integer,sku:code", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows[0]["code"], "SKU001");
    assert_eq!(rows[0]["quantity"], 100);
    assert!(rows[0].get("sku").is_none());
    assert!(rows[0].get("qty").is_none());
    // untouched column keeps its natural name
    assert_eq!(rows[0]["price"], 9.99);
}

#[test]
fn keys_flag_array_format_with_custom_pipe_separator_is_not_mistaken_for_the_keys_delimiter() {
    // Format::Array's own custom split character lives in parentheses, e.g. "text[](|)"
    // -- since --keys itself already uses "|" to separate source_key/format/default, a
    // naive split on every "|" would chop this apart before Format::from_str ever saw
    // it (the "|" inside "(|)" would be mistaken for the format/default delimiter),
    // silently falling back to the default "," separator instead.
    let path = write_csv("keys_array_pipe_sep.csv", "id,editors\n1,Alice|Bob\n");
    let out = run(&["-jr", "-k", "editors|text[](|)", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["editors"], serde_json::json!(["Alice", "Bob"]));
}

#[test]
fn keys_flag_array_format_with_custom_pipe_separator_survives_multiple_keys_entries() {
    // Same as above, but combined with a second, unrelated --keys entry -- the outer
    // comma-separated entry list must also leave the "|" inside "(|)" alone.
    let path = write_csv(
        "keys_array_pipe_sep_multi.csv",
        "id,files,editors\n1,a.pdf,Alice|Bob\n",
    );
    let out = run(&["-jr", "-k", "files:documents,editors|text[](|)", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["documents"], "a.pdf");
    assert_eq!(v[0]["editors"], serde_json::json!(["Alice", "Bob"]));
}

#[test]
fn keys_flag_array_format_with_custom_comma_separator_survives_the_entries_split() {
    // The outer --keys entry list is itself comma-separated, so an explicit "(,)" --
    // the same character as the default separator, just spelled out -- must also
    // survive without being mistaken for the boundary between two --keys entries.
    let path = write_csv("keys_array_comma_sep.csv", "id,tags\n1,\"x,y\"\n");
    let out = run(&["-jr", "-k", "tags|text[](,)", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["tags"], serde_json::json!(["x", "y"]));
}

#[test]
fn keys_flag_array_format_casts_elements_to_real_json_numbers_not_strings() {
    // Every array-format test above uses string elements -- this locks in that "int[]"/
    // "float[]" actually cast each split piece to a genuine JSON number, not just split
    // into an array of number-looking strings.
    let path = write_csv("keys_array_int_cast.csv", "id,scores\n1,\"85,92,78\"\n");
    let out = run(&["-jr", "-k", "scores|int[]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["scores"], serde_json::json!([85, 92, 78]));
    for score in v[0]["scores"].as_array().unwrap() {
        assert!(score.is_number(), "expected a number, got {}", score);
    }

    // an explicit "(,)" -- the same character as the default -- behaves identically
    let path2 = write_csv("keys_array_int_cast_explicit_sep.csv", "id,scores\n1,\"85,92,78\"\n");
    let out2 = run(&["-jr", "-k", "scores|int[](,)", path2.to_str().unwrap()]);
    assert!(out2.status.success(), "stderr: {}", stderr(&out2));
    let v2 = parse_json(&stdout(&out2));
    assert_eq!(v2[0]["scores"], serde_json::json!([85, 92, 78]));
}

#[test]
fn keys_flag_array_format_accepts_a_js_like_quoted_split_call() {
    // Some developers reach for a more familiar-looking "string[].split('|')" instead
    // of the terser "string[](|)" -- the library ignores whatever text sits between "]"
    // and "(" (so the function name itself is never actually inspected) and strips a
    // matching pair of quotes from the parenthesized content if present. Both forms,
    // and both quote styles, must produce the same split.
    let path = write_csv("keys_array_split_call.csv", "id,editors\n1,Alice|Bob\n");
    for keys_value in [
        "editors|string[].split('|')",
        r#"editors|string[].split("|")"#,
        "editors|string[](|)",
    ] {
        let out = run(&["-jr", "-k", keys_value, path.to_str().unwrap()]);
        assert!(out.status.success(), "keys={} stderr: {}", keys_value, stderr(&out));
        let v = parse_json(&stdout(&out));
        assert_eq!(v[0]["editors"], serde_json::json!(["Alice", "Bob"]), "keys={}", keys_value);
    }
}

#[test]
fn keys_flag_array_format_split_call_accepts_a_multi_char_separator() {
    let path = write_csv("keys_array_split_call_multichar.csv", "id,editors\n1,Alice::Bob\n");
    let out = run(&["-jr", "-k", "editors|string[].split('::')", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["editors"], serde_json::json!(["Alice", "Bob"]));
}

#[test]
fn keys_flag_array_format_split_call_survives_alongside_another_keys_entry() {
    // The quoted "|" sits inside parentheses, so it must survive both the outer
    // comma-separated entry split and the source_key/format/default pipe split.
    let path = write_csv(
        "keys_array_split_call_multi.csv",
        "id,files,editors\n1,a.pdf,Alice|Bob\n",
    );
    let out = run(&[
        "-jr", "-k", "files:documents,editors|string[].split('|')", path.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["documents"], "a.pdf");
    assert_eq!(v[0]["editors"], serde_json::json!(["Alice", "Bob"]));
}

#[test]
fn keys_flag_array_format_unrecognized_type_prefix_silently_falls_back_to_plain_strings() {
    // The type before "[]" must be a real format code ("string"/"text"/"int"/...) --
    // this is NOT the same "anything goes" leniency as the text between "]" and "(",
    // which really is ignored. An unrecognized word here (e.g. the column's own name,
    // as in the very first version of this pattern) doesn't error: it silently falls
    // back to Format::Auto, which for an array *element* renders as a plain string --
    // so it happens to look identical to "string[]" for already-textual data, but would
    // NOT cast elements to a number the way an explicit "int[]" does. Locking in this
    // fallback behavior so it doesn't regress into an error (or into surprise numeric
    // casting) without a deliberate decision either way.
    let path = write_csv(
        "keys_array_unrecognized_prefix.csv",
        "id,editors,codes\n1,Alice|Bob,42|100\n",
    );
    let out = run(&[
        "-jr", "-k", "editors|editors[](|),codes|codes[](|)", path.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["editors"], serde_json::json!(["Alice", "Bob"]));
    // codes look numeric but stay strings, since "codes" isn't "int"/"integer"
    assert_eq!(v[0]["codes"], serde_json::json!(["42", "100"]));
}

#[test]
fn colstyle_flag_bare_value_applies_to_every_field() {
    // "-c c01" (no ":all" suffix) should behave the same as "-c c01:all" -- it used to be
    // a silent no-op, since matching required both a key AND an explicit mode after ":".
    let path = fixture("products.xlsx");
    let bare = run(&["--json", "-m", "1", "-c", "c01", path.to_str().unwrap()]);
    assert!(bare.status.success());
    let bare_json = parse_json(&stdout(&bare));

    let explicit = run(&["--json", "-m", "1", "-c", "c01:all", path.to_str().unwrap()]);
    assert!(explicit.status.success());
    let explicit_json = parse_json(&stdout(&explicit));

    assert_eq!(bare_json["fields"], explicit_json["fields"]);
    assert_eq!(bare_json["column_style"], "C01 override");
    assert_eq!(bare_json["fields"], serde_json::json!(["c01", "c02", "c03", "c04", "c05"]));
}

#[test]
fn colstyle_flag_bare_a1_applies_to_every_field() {
    let path = fixture("products.xlsx");
    let out = run(&["--json", "-m", "1", "-c", "a1", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["column_style"], "A1 override");
    assert_eq!(v["fields"], serde_json::json!(["a", "b", "c", "d", "e"]));
}

#[test]
fn colstyle_flag_accepts_r1_and_r1c1_as_aliases_for_c01() {
    // r1/R1C1-style is a common spreadsheet-programming convention for the same
    // zero-padded column numbering as c01/c02/... -- but bare "r" (no digit) is NOT
    // an alias; it isn't a recognised style at all and falls through to the default.
    let path = fixture("products.xlsx");
    let expected = serde_json::json!(["c01", "c02", "c03", "c04", "c05"]);

    for style in ["r1", "R1", "r1c1", "R1C1"] {
        let out = run(&["--json", "-m", "1", "-c", style, path.to_str().unwrap()]);
        assert!(out.status.success());
        let v = parse_json(&stdout(&out));
        assert_eq!(v["column_style"], "C01 override", "style '{}' should map to C01", style);
        assert_eq!(v["fields"], expected, "style '{}' should map to C01", style);
    }

    // bare "r" is not a recognised style -- falls through to the default (no-op)
    let out = run(&["--json", "-m", "1", "-c", "r", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["column_style"], "A1 auto");
}

#[test]
fn a1_flag_is_shorthand_for_colstyle_a1_but_explicit_colstyle_still_wins() {
    let path = fixture("products.xlsx");

    // -A is the primary short flag (matching -R for R1C1 mode); -a is an accepted alias.
    let out_shorthand = run(&["--json", "-m", "1", "-A", path.to_str().unwrap()]);
    assert!(out_shorthand.status.success());
    let out_alias = run(&["--json", "-m", "1", "-a", path.to_str().unwrap()]);
    assert!(out_alias.status.success());
    let out_explicit = run(&["--json", "-m", "1", "-c", "a1", path.to_str().unwrap()]);
    assert!(out_explicit.status.success());
    assert_eq!(
        parse_json(&stdout(&out_shorthand))["fields"],
        parse_json(&stdout(&out_explicit))["fields"]
    );
    assert_eq!(
        parse_json(&stdout(&out_alias))["fields"],
        parse_json(&stdout(&out_explicit))["fields"]
    );

    // an explicit --colstyle overrides the -A shorthand rather than conflicting with it
    let out_both = run(&["--json", "-m", "1", "-A", "-c", "c01", path.to_str().unwrap()]);
    assert!(out_both.status.success());
    let v = parse_json(&stdout(&out_both));
    assert_eq!(v["column_style"], "C01 override");
}

#[test]
fn colstyle_padding_width_scales_with_column_count() {
    // Under 100 columns, c01-style padding is 2 digits (products.xlsx has 5 columns).
    let narrow = fixture("products.xlsx");
    let out = run(&["--json", "-m", "1", "-c", "c1", narrow.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["fields"], serde_json::json!(["c01", "c02", "c03", "c04", "c05"]));

    // 100+ columns bumps the padding to 3 digits: c001..c120, not c01..c120.
    let wide = fixture("wide_columns.csv");
    let out = run(&["--json", "-m", "1", "-c", "c1", wide.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    let fields = v["fields"].as_array().expect("fields should be an array");
    assert_eq!(fields.len(), 120);
    assert_eq!(fields[0], "c001");
    assert_eq!(fields[8], "c009");
    assert_eq!(fields[99], "c100");
    assert_eq!(fields[119], "c120");
}

#[test]
fn sheet_selection_by_name() {
    let path = fixture("multi_sheet.xlsx");
    let out = run(&["-l", "-s", "Details", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["note"], "first");
    assert_eq!(rows[1]["note"], "second");
}

#[test]
fn sheet_selection_by_name_is_fuzzy() {
    // Case-insensitive, ignoring spaces/punctuation -- see the library's own
    // match_sheet_name_and_index tests for the underlying matching logic; this confirms
    // it end-to-end through the actual --sheet flag.
    let path = fixture("multi_sheet.xlsx");
    // case, surrounding whitespace, and surrounding punctuation are all ignored
    for variant in ["DETAILS", "details", "  Details  ", "[Details]", "Details!"] {
        let out = run(&["-l", "-s", variant, path.to_str().unwrap()]);
        assert!(out.status.success(), "variant '{}' should succeed", variant);
        let rows = parse_jsonl_rows(&stdout(&out));
        assert_eq!(rows.len(), 2, "variant '{}' got: {:?}", variant, rows);
        assert_eq!(rows[0]["note"], "first", "variant '{}'", variant);
    }

    // punctuation *within* the name introduces a new word boundary, so it's a different
    // snake_case string, not a fuzzy match -- "de-tails" is not the same as "Details"
    let out = run(&["-l", "-s", "de-tails", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows[0]["region"], "North", "unmatched --sheet falls back to the first sheet");
}

#[test]
fn sheet_selection_by_index() {
    let path = fixture("multi_sheet.xlsx");
    // index 1 is the "Details" sheet (0 is "Summary")
    let out = run(&["-l", "-i", "1", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["note"], "first");
}

#[test]
fn sheet_selection_by_number_is_index_plus_one() {
    // --number/-n is 1-based, --index/-i is 0-based -- -n 2 and -i 1 should be
    // identical (both select the "Details" sheet).
    let path = fixture("multi_sheet.xlsx");
    let out_number = run(&["-l", "-n", "2", path.to_str().unwrap()]);
    let out_index = run(&["-l", "-i", "1", path.to_str().unwrap()]);
    assert!(out_number.status.success());
    assert!(out_index.status.success());
    assert_eq!(stdout(&out_number), stdout(&out_index));

    // -n 1 selects the first sheet, same as the default (no -n/-i at all)
    let out_number_1 = run(&["-l", "-n", "1", path.to_str().unwrap()]);
    let out_default = run(&["-l", path.to_str().unwrap()]);
    assert!(out_number_1.status.success());
    assert_eq!(stdout(&out_number_1), stdout(&out_default));
}

#[test]
fn number_flag_rejects_zero_and_conflicts_with_index() {
    let path = fixture("multi_sheet.xlsx");

    // sheets are numbered starting at 1 -- 0 is invalid, not "the first sheet"
    let out = run(&["-n", "0", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("sheets are numbered starting at 1"), "got: {}", stderr(&out));

    // --number and --index are two ways of saying the same thing -- passing both is
    // ambiguous, so clap rejects it outright rather than silently picking one
    let out = run(&["-n", "1", "-i", "0", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("cannot be used with"), "got: {}", stderr(&out));
}

#[test]
fn preview_mode_lists_every_sheet() {
    let path = fixture("multi_sheet.xlsx");
    let out = run(&["-p", path.to_str().unwrap()]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("Summary"), "got: {}", text);
    assert!(text.contains("Details"), "got: {}", text);
    assert!(text.contains("multimode: true"), "got: {}", text);
}

#[test]
fn preview_with_rows_only_does_not_drop_any_sheet() {
    // Regression: -p -r (and -p -r --json) used to silently return only the *first*
    // sheet's rows -- data_set.rows()/to_vec() only ever look at the first sheet, which
    // is correct for single-sheet results but silently dropped every other sheet in a
    // --preview (multimode) result.
    let path = fixture("multi_sheet.xlsx");

    let out = run(&["-p", "-r", "--json", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    let blocks = v.as_array().expect("top-level value should be an array of per-sheet blocks");
    assert_eq!(blocks.len(), 2, "both sheets should be present, got: {}", v);
    assert_eq!(blocks[0]["sheet"], "summary");
    assert_eq!(blocks[0]["rows"][0]["region"], "North");
    assert_eq!(blocks[1]["sheet"], "details");
    assert_eq!(blocks[1]["rows"][0]["note"], "first");

    // same fix applies without --json (plain -p -r)
    let out = run(&["-p", "-r", path.to_str().unwrap()]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("\"sheet\":\"summary\""), "got: {}", text);
    assert!(text.contains("\"sheet\":\"details\""), "got: {}", text);
}

// --- real-world sample files (from the spreadsheet_to_json library's own test data) ---

#[test]
fn real_world_xlsx_parses_all_data_rows() {
    let path = fixture("sample-data-1.xlsx");
    let out = run(&["-l", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    // 401 rows in the sheet including the header, so 400 data rows
    assert_eq!(rows.len(), 400);
    assert_eq!(rows[0]["id"], 1.0);
    assert_eq!(rows[0]["first_name"], "Dulce");
    assert_eq!(rows[0]["country"], "United States");
    assert_eq!(rows[399]["id"], 400.0);
    assert_eq!(rows[399]["last_name"], "Lafollette");
}

#[test]
fn keys_flag_casts_native_datetime_column_to_date_only() {
    // Regression: a per-column Format::Date override used to be silently ignored for
    // real (non-string) datetime cells -- only the row-wide --date-only flag was ever
    // consulted -- so casting a single datetime column to date-only had no effect at all.
    let path = fixture("sample-data-1.xlsx");
    let out = run(&["-l", "-k", "start_time|date", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    // exactly 400 data rows -- no leaked header row (see next test) and no dropped rows
    assert_eq!(rows.len(), 400);
    assert_eq!(rows[0]["start_time"], "2023-06-15");
    // other columns are untouched
    assert_eq!(rows[0]["first_name"], "Dulce");
}

#[test]
fn keys_flag_with_format_override_does_not_leak_header_row() {
    // Regression: applying any non-Auto Format via --keys used to corrupt the header-row
    // de-duplication check on xlsx/ods files, because it compared the header row's own
    // text *after* running it through that format (e.g. a date parse turns "start_time"
    // into null), which no longer matched the literal header text -- so the header row
    // was wrongly kept as a bogus extra data row.
    let path = fixture("sample-data-1.xlsx");
    let out = run(&["-l", "-k", "start_time|date", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 400);
    // the bogus leaked row looked like {"id": "id", "first_name": "First name", ...}
    assert_ne!(rows[0]["id"], "id");
    assert_eq!(rows[0]["id"], 1.0);
}

#[test]
fn body_start_skips_gap_between_header_row_and_real_data() {
    // header_gap.xlsx: row 0 title, row 1 notes, row 2 header ("sku", "qty"), row 3
    // blank, rows 4-5 real data.
    let path = fixture("header_gap.xlsx");

    // baseline: -t alone (no --body-start) captures the blank gap row as data
    let out = run(&["-l", "-t", "3", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 3, "gap row plus SKU001/SKU002");
    assert_eq!(rows[0]["sku"], serde_json::Value::Null);

    // --body-start skips the gap row entirely
    let out = run(&["-l", "-t", "3", "-b", "5", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 2, "just SKU001 and SKU002");
    assert_eq!(rows[0]["sku"], "SKU001");
    assert_eq!(rows[0]["qty"], 10.0);
    assert_eq!(rows[1]["sku"], "SKU002");
}

#[test]
fn json_mode_reports_auto_detected_header_row_and_body_start() {
    // Regression: --json's header_row/body_start used to just echo back
    // opts.header_row/opts.data_row_index, which stay null/unset whenever detection (not
    // an explicit --top/--body-start override) resolved them -- so the reported metadata
    // showed null even though the file was read correctly using row 3 as the header and
    // row 5 as the first data row. No --top/--body-start given here: auto-detection alone
    // must resolve and report the same values as the explicit -t 3 -b 5 case above.
    let path = fixture("header_gap.xlsx");
    let out = run(&["--json", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["header_row"], 3);
    assert_eq!(v["header_index"], 2);
    assert_eq!(v["body_start"], 5);
    assert_eq!(v["body_index"], 4);
}

#[test]
fn header_index_and_body_index_are_zero_based_equivalents() {
    // --header-index/--body-index are the 0-based direct-passthrough forms of
    // --top/--body-start (1-based) -- -t 3 -b 5 and --header-index 2 --body-index 4
    // should produce identical output.
    let path = fixture("header_gap.xlsx");
    let out_one_based = run(&["-l", "-t", "3", "-b", "5", path.to_str().unwrap()]);
    let out_zero_based = run(&["-l", "--header-index", "2", "--body-index", "4", path.to_str().unwrap()]);
    assert!(out_one_based.status.success());
    assert!(out_zero_based.status.success());
    assert_eq!(stdout(&out_one_based), stdout(&out_zero_based));
}

#[test]
fn top_and_body_start_reject_zero_and_conflict_with_index_variants() {
    let path = fixture("header_gap.xlsx");

    // rows are numbered starting at 1 -- 0 is invalid
    let out = run(&["-t", "0", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("rows are numbered starting at 1"), "got: {}", stderr(&out));

    let out = run(&["-b", "0", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("rows are numbered starting at 1"), "got: {}", stderr(&out));

    // --top/--header-index and --body-start/--body-index are each two ways of saying the
    // same thing -- passing both sides of a pair is rejected rather than silently picking one
    let out = run(&["-t", "1", "--header-index", "0", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("cannot be used with"), "got: {}", stderr(&out));

    let out = run(&["-b", "1", "--body-index", "0", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("cannot be used with"), "got: {}", stderr(&out));
}

#[test]
fn keys_flag_casts_genuine_excel_date_cell_to_date_only() {
    // A cell Excel itself formats as a plain "Date" (custom number format "yyyy-mm-dd",
    // no time shown) is still stored internally as the same datetime serial value as any
    // full datetime cell, with an all-zero time component -- Excel/calamine don't expose
    // a way to tell "this cell's format is date-only" apart from "this cell just happens
    // to be exactly midnight", so by default it renders with the full ISO datetime
    // (including the meaningless T00:00:00.000Z). --keys "field|date" is the fix.
    let path = fixture("date_only.xlsx");
    let default_out = run(&["-l", path.to_str().unwrap()]);
    assert!(default_out.status.success());
    let default_rows = parse_jsonl_rows(&stdout(&default_out));
    assert_eq!(default_rows[0]["occurred_on"], "2023-09-08T00:00:00.000Z");

    let cast_out = run(&["-l", "-k", "occurred_on|date", path.to_str().unwrap()]);
    assert!(cast_out.status.success());
    let cast_rows = parse_jsonl_rows(&stdout(&cast_out));
    assert_eq!(cast_rows[0]["occurred_on"], "2023-09-08");
}

#[test]
fn real_world_ods_default_sheet_is_first_sheet() {
    let path = fixture("sample-data-2.ods");
    let out = run(&["-l", "-m", "1", path.to_str().unwrap()]);
    assert!(out.status.success());
    let rows = parse_jsonl_rows(&stdout(&out));
    assert_eq!(rows.len(), 1);
    // without --preview, only the first worksheet ("Rsults-2") is read
    assert_eq!(rows[0]["first"], "Sherron");
    assert_eq!(rows[0]["last"], "Ascencio");
}

#[test]
fn real_world_ods_preview_lists_both_sheets_with_correct_totals() {
    let path = fixture("sample-data-2.ods");
    let out = run(&["-p", path.to_str().unwrap()]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("row count: 118"), "got: {}", text);
    assert!(text.contains("Sheet `Rsults-2` (17)"), "got: {}", text);
    assert!(text.contains("Sheet `results 1` (101)"), "got: {}", text);
}

// --- --json mode: one structured object per invocation, for piping to jq ---

fn parse_json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("invalid JSON output: {}\n---\n{}", e, text))
}

#[test]
fn json_mode_single_sheet_has_expected_shape() {
    let path = fixture("products.xlsx");
    let out = run(&["--json", "-m", "2", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));

    assert_eq!(v["extension"], "xlsx");
    assert_eq!(v["sheets"], serde_json::json!(["products"]));
    assert_eq!(v["column_style"], "A1 auto");
    assert_eq!(v["selected_sheet"], "products");
    assert_eq!(v["row_count"], 4); // 3 data rows + header
    assert_eq!(v["fields"], serde_json::json!(["sku", "name", "price", "qty", "in_stock"]));
    assert_eq!(v["multimode"], false);
    assert_eq!(v["sheet_indices"], 0);
    assert_eq!(v["file name"], "products.xlsx");
    assert_eq!(v["max_rows"], 2);
    assert_eq!(v["mode"], "JSON");
    assert_eq!(v["headers"], "capture");
    // products.xlsx has a normal header at row 0 -- header_row/body_start report the
    // *resolved* (auto-detected, here) 1-based row numbers, header_index/body_index
    // their 0-based equivalents, matching --top/--header-index and --body-start/--body-index.
    assert_eq!(v["header_row"], 1);
    assert_eq!(v["header_index"], 0);
    assert_eq!(v["body_start"], 2);
    assert_eq!(v["body_index"], 1);
    assert_eq!(v["decimal_separator"], ".");
    assert_eq!(v["date_mode"], "date/time");

    let data = v["data"].as_array().expect("data should be an array");
    assert_eq!(data.len(), 2); // capped by -m 2
    assert_eq!(data[0]["sku"], "SKU001");
    assert_eq!(data[0]["price"], 9.99);
    assert_eq!(data[0]["in_stock"], true);
}

#[test]
fn json_mode_omits_sheet_fields_for_csv() {
    let path = fixture("products.csv");
    let out = run(&["--json", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));

    assert_eq!(v["extension"], "csv");
    let obj = v.as_object().unwrap();
    for key in ["sheets", "column_style", "selected_sheet", "sheet_indices"] {
        assert!(!obj.contains_key(key), "'{}' should be absent for CSV, got: {}", key, v);
    }

    let data = v["data"].as_array().expect("data should be an array");
    assert_eq!(data.len(), 3);
    assert_eq!(data[0]["sku"], "SKU101");
    assert_eq!(data[0]["in_stock"], true);
}

#[test]
fn json_mode_preview_returns_data_per_sheet() {
    let path = fixture("multi_sheet.xlsx");
    let out = run(&["--json", "-p", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));

    assert_eq!(v["multimode"], true);
    assert_eq!(v["sheets"], serde_json::json!(["summary", "details"]));
    // no single selected sheet or index when every sheet is being read
    let obj = v.as_object().unwrap();
    assert!(!obj.contains_key("selected_sheet"));
    assert!(!obj.contains_key("sheet_indices"));

    let data = v["data"].as_array().expect("data should be an array");
    assert_eq!(data.len(), 2);
    assert_eq!(data[0]["sheet"], "summary");
    assert_eq!(data[0]["rows"][0]["region"], "North");
    assert_eq!(data[1]["sheet"], "details");
    assert_eq!(data[1]["rows"][0]["note"], "first");
}

#[test]
fn json_mode_preview_has_top_level_columns_map_not_per_sheet_fields() {
    // Field names for a multi-sheet result live once each in the top-level "columns"
    // map ({sheet_key: [field_names]}), not repeated as "fields" inside every "data"
    // sheet block -- keeps a single source of truth instead of two copies of the same
    // names living in different places.
    let path = fixture("multi_sheet.xlsx");
    let out = run(&["--json", "-p", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["columns"], serde_json::json!({
        "summary": ["region", "total"],
        "details": ["id", "note"]
    }));

    let data = v["data"].as_array().expect("data should be an array");
    for block in data {
        assert!(block.get("fields").is_none(), "got: {}", v);
    }
}

#[test]
fn json_mode_single_sheet_has_no_columns_map() {
    let path = fixture("products.xlsx");
    let out = run(&["--json", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert!(v.as_object().unwrap().get("columns").is_none(), "got: {}", v);
    assert_eq!(v["fields"], serde_json::json!(["sku", "name", "price", "qty", "in_stock"]));
}

#[test]
fn exclude_cells_flag_drops_row_values_but_keeps_columns_in_json_mode() {
    // Regression: --exclude-cells only ever affected the plain-text output path --
    // combined with --json it was silently ignored and full row data was still printed.
    let path = fixture("multi_sheet.xlsx");

    // multi-sheet: top-level "columns" survives cells being excluded; "data" is replaced
    // entirely by a {sheet_key: row_count} "row_counts" map -- no rows, no fields (both
    // already covered elsewhere), just the one number per sheet that "data" would
    // otherwise carry inside a needless {sheet, row_count} wrapper.
    let out = run(&["--json", "-p", "-x", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["columns"], serde_json::json!({
        "summary": ["region", "total"],
        "details": ["id", "note"]
    }));
    assert_eq!(v["row_counts"], serde_json::json!({
        "summary": 3,
        "details": 3
    }));
    assert!(v.as_object().unwrap().get("data").is_none(), "got: {}", v);

    // single-sheet: "data" would always be an empty array here, so it's omitted entirely
    let path = fixture("products.xlsx");
    let out = run(&["--json", "-x", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert!(v.as_object().unwrap().get("data").is_none(), "got: {}", v);
    assert_eq!(v["fields"], serde_json::json!(["sku", "name", "price", "qty", "in_stock"]));

    // plain text mode (no --json) is unaffected by this fix -- still the pre-existing
    // options dump, not a data-derived overview
    let out = run(&["-x", path.to_str().unwrap()]);
    assert!(out.status.success());
    assert!(stdout(&out).contains("column style:"), "got: {}", stdout(&out));
}

#[test]
fn overview_flag_is_the_visible_name_exclude_cells_a_hidden_alias() {
    // --overview replaced --exclude-cells as the primary, more approachable long name;
    // --exclude-cells keeps working (a hidden clap alias) so existing scripts don't break,
    // it just no longer shows up in --help. -x, --overview, and --exclude-cells must all
    // produce identical output.
    let path = fixture("products.xlsx");
    let short = run(&["--json", "-x", path.to_str().unwrap()]);
    let overview = run(&["--json", "--overview", path.to_str().unwrap()]);
    let legacy = run(&["--json", "--exclude-cells", path.to_str().unwrap()]);
    assert!(short.status.success());
    assert!(overview.status.success());
    assert!(legacy.status.success());
    assert_eq!(stdout(&short), stdout(&overview));
    assert_eq!(stdout(&short), stdout(&legacy));

    // --exclude-cells stays functional, and the long_help text says as much for anyone
    // who knew it by that name -- but it's not listed as a flag name of its own; the
    // header line advertises only -x, --overview.
    let help = run(&["--help"]);
    let help_text = stdout(&help);
    let header_line = help_text.lines().find(|l| l.trim_start().starts_with("-x,"))
        .unwrap_or_else(|| panic!("no -x flag header line found, got: {}", help_text));
    assert_eq!(header_line.trim(), "-x, --overview");
}

#[test]
fn json_mode_combined_with_rows_prints_only_rows_pretty_printed() {
    // --json must not override -r's "rows only" output mode -- it should only change
    // how those rows get formatted (indented, multi-line) instead of switching to the
    // full metadata-wrapped object.
    let path = fixture("products.xlsx");
    let out = run(&["-r", "--json", path.to_str().unwrap()]);
    assert!(out.status.success());
    let text = stdout(&out);
    let v = parse_json(&text);

    // just the rows array, no metadata wrapper
    let rows = v.as_array().expect("top-level value should be an array of rows");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["sku"], "SKU001");
    assert!(v.get("extension").is_none(), "should not include metadata fields, got: {}", v);
    assert!(v.get("data").is_none(), "should not be wrapped in a 'data' field, got: {}", v);

    // and it should actually be indented/multi-line, unlike plain -r
    assert!(text.contains("\n  "), "expected indented multi-line JSON, got: {}", text);
}

#[test]
fn debug_flag_does_not_corrupt_json_output() {
    // Regression: --debug used to always print "Total processing time: ..." as a plain
    // text line on stdout, which broke any JSON output it was combined with -- a jq
    // consumer would choke on the trailing non-JSON line. --debug must never write to
    // stdout when the output is JSON.
    let path = fixture("products.xlsx");

    // full --json object: stdout must still parse as one JSON value, with timing
    // embedded as a real, queryable field rather than appended as text.
    let out = run(&["--debug", "--json", "-m", "1", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert!(v["processing_time_ms"].is_number(), "got: {}", v);
    assert!(stderr(&out).is_empty(), "timing should not also go to stderr here, got: {}", stderr(&out));

    // -r --json: stdout must still parse as a bare array; timing goes to stderr instead.
    let out = run(&["--debug", "-r", "--json", "-m", "1", path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert!(v.is_array(), "got: {}", v);
    assert!(stderr(&out).contains("Total processing time"), "got: {}", stderr(&out));

    // -l (JSONL): every stdout line must still parse as JSON; timing goes to stderr.
    let out = run(&["--debug", "-l", "-m", "1", path.to_str().unwrap()]);
    assert!(out.status.success());
    for line in stdout(&out).lines() {
        parse_json(line);
    }
    assert!(stderr(&out).contains("Total processing time"), "got: {}", stderr(&out));
}

/// --deferred now hands off to a detached background worker and returns immediately (see
/// launch_background_export in main.rs), so the export file may still be empty/partial
/// right when the command returns. Polls briefly for the expected content to land.
fn wait_for_file_lines(path: &std::path::Path, expected_lines: usize) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Ok(content) = std::fs::read_to_string(path) {
            if content.lines().count() >= expected_lines {
                return content;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {} to have {} lines",
            path.display(),
            expected_lines
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn deferred_flag_returns_immediately_and_streams_in_the_background() {
    let path = fixture("products.csv");
    let export_path = std::env::temp_dir().join("spread_cli_test_deferred_custom.jsonl");
    let log_path = std::env::temp_dir().join("spread_cli_test_deferred_custom.jsonl.log");
    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);

    let out = run(&[
        "-r", "-l", "-d",
        "--output", export_path.to_str().unwrap(),
        path.to_str().unwrap(),
    ]);
    assert!(out.status.success());

    // no row data on stdout in deferred mode -- just a message pointing at the file,
    // returned by the foreground process before the background worker has necessarily
    // finished (or even started) writing.
    assert!(
        stdout(&out).contains(&format!("exporting to {}", export_path.display())),
        "got: {}",
        stdout(&out)
    );

    let written = wait_for_file_lines(&export_path, 3);
    let rows: Vec<serde_json::Value> = written.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["sku"], "SKU101");

    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);
}

#[test]
fn deferred_flag_respects_max_row_scan_cap() {
    // Regression test: the library's CSV streaming path (which -d/--deferred uses)
    // never checked -m/--max at all -- it would export every row in the file
    // regardless of the cap, unlike the direct/in-memory read path.
    let path = fixture("products.csv");
    let export_path = std::env::temp_dir().join("spread_cli_test_deferred_max.jsonl");
    let log_path = std::env::temp_dir().join("spread_cli_test_deferred_max.jsonl.log");
    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);

    let out = run(&[
        "-r", "-l", "-d", "-m", "2",
        "--output", export_path.to_str().unwrap(),
        path.to_str().unwrap(),
    ]);
    assert!(out.status.success());

    let written = wait_for_file_lines(&export_path, 2);
    // products.csv has 3 data rows -- give the (tiny) background export a moment to
    // finish, then confirm it never wrote a third line past the -m 2 cap.
    std::thread::sleep(std::time::Duration::from_millis(200));
    let written = std::fs::read_to_string(&export_path).unwrap_or(written);
    let rows: Vec<serde_json::Value> = written.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(rows.len(), 2, "-m 2 should cap the streamed export at 2 rows, not export every row in the file");

    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);
}

#[test]
fn deferred_flag_creates_parent_directories_for_custom_file_path() {
    let path = fixture("products.csv");
    let export_dir = std::env::temp_dir().join("spread_cli_test_nested_export_dir");
    let export_path = export_dir.join("sub").join("out.jsonl");
    let _ = std::fs::remove_dir_all(&export_dir);

    let out = run(&["-r", "-l", "-d", "--output", export_path.to_str().unwrap(), path.to_str().unwrap()]);
    assert!(out.status.success());
    // the export file is created synchronously in the foreground before the background
    // worker is even spawned, so this is guaranteed to exist immediately -- no need to wait.
    assert!(export_path.exists(), "expected {} to have been created", export_path.display());

    let _ = std::fs::remove_dir_all(&export_dir);
}

#[test]
fn deferred_flag_with_json_reports_backgrounded_export_as_valid_json() {
    let path = fixture("products.csv");
    let export_path = std::env::temp_dir().join("spread_cli_test_deferred_json.jsonl");
    let log_path = std::env::temp_dir().join("spread_cli_test_deferred_json.jsonl.log");
    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);

    // full --json object: reports the background hand-off itself, not the export's
    // eventual row data (which isn't necessarily written yet).
    let out = run(&["--json", "-d", "--output", export_path.to_str().unwrap(), path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["output_reference"], export_path.to_str().unwrap());
    assert_eq!(v["log_file"], format!("{}.log", export_path.display()));
    assert_eq!(v["background"], true);

    wait_for_file_lines(&export_path, 3);
    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);

    // -rj (bundled -r --json) + deferred: stdout must still be a single valid JSON value
    let out = run(&["-rj", "-d", "--output", export_path.to_str().unwrap(), path.to_str().unwrap()]);
    assert!(out.status.success());
    let v = parse_json(&stdout(&out));
    assert_eq!(v["output_reference"], export_path.to_str().unwrap());

    wait_for_file_lines(&export_path, 3);
    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&log_path);
}

#[test]
fn json_mode_reports_errors_as_json_on_stderr() {
    let out = run(&["--json", "./does-not-exist.xlsx"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout(&out).is_empty());
    let v = parse_json(&stderr(&out));
    assert!(
        v["error"].as_str().unwrap_or("").contains("file not found"),
        "got: {}",
        v
    );
}

// --- --keys placeholder patterns ---

fn write_csv(filename: &str, content: &str) -> PathBuf {
    let path = std::env::temp_dir().join(filename);
    std::fs::write(&path, content).unwrap();
    path
}

// --- --keys dotted targets (nested objects) ---

#[test]
fn keys_dotted_target_nests_sibling_columns_in_one_object() {
    let path = write_csv("keys_dotted_geo.csv", "name,lat,lng\nLittleton,53.1,-1.9\n");
    let out = run(&["-jr", "--keys", "lat: geo.lat, lng: geo.lng", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"name": "Littleton", "geo": {"lat": 53.1, "lng": -1.9}}));
}

#[test]
fn keys_dotted_target_supports_deeper_paths_formats_and_snake_cases_segments() {
    let path = write_csv("keys_dotted_deep.csv", "name,lat,lng\nLittleton,53.1,-1.9\n");
    let out = run(&["-jr", "--keys", "lat:Place.Geo.Lat|int,lng:place.geo.lng,name:place.label", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"place": {"geo": {"lat": 53, "lng": -1.9}, "label": "Littleton"}}));
}

#[test]
fn keys_dotted_target_is_filterable_and_listed_by_full_path() {
    let path = write_csv("keys_dotted_filter.csv", "name,lat,lng\nLittleton,53.1,-1.9\nSouthville,50.2,-1.1\n");
    let out = run(&["-jr", "--keys", "lat:geo.lat,lng:geo.lng", "--filter", "geo.lat > 52", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v, serde_json::json!([{"name": "Littleton", "geo": {"lat": 53.1, "lng": -1.9}}]));

    let out = run(&["-j", "--keys", "lat:geo.lat,lng:geo.lng", path.to_str().unwrap()]);
    let v = parse_json(&stdout(&out));
    assert_eq!(v["fields"], serde_json::json!(["name", "geo.lat", "geo.lng"]));
}

#[test]
fn keys_dotted_target_with_empty_segment_reports_error() {
    let path = write_csv("keys_dotted_bad.csv", "name,lat,lng\nLittleton,53.1,-1.9\n");
    for bad in ["lat:geo.", "lat:.lat", "lat:geo..lat"] {
        let out = run(&["-jr", "--keys", bad, path.to_str().unwrap()]);
        assert!(!out.status.success(), "{bad} should fail");
        assert!(stderr(&out).contains("not a valid nested path") || stdout(&out).contains("not a valid nested path"), "{bad}: {}", stderr(&out));
    }
}

#[test]
fn keys_dotted_targets_that_clash_report_an_error_instead_of_dropping_a_column() {
    let path = write_csv("keys_dotted_clash.csv", "name,lat,lng\nLittleton,53.1,-1.9\n");
    for (bad, expected) in [
        ("lat:geo,lng:geo.lng", "both a value and the object"),
        ("lat:geo.lat,lng:geo", "both a value and the object"),
        ("lat:geo.lat,lng:geo.lat.x", "both a value and the object"),
        ("lat|float,lng:lat.lng", "both a value and the object"),
        ("lat:geo.lat,lng:Geo.Lat", "already the target"),
    ] {
        let out = run(&["-jr", "--keys", bad, path.to_str().unwrap()]);
        assert!(!out.status.success(), "{bad} should fail");
        assert!(stderr(&out).contains(expected) || stdout(&out).contains(expected), "{bad}: {}", stderr(&out));
    }
    // Neighbours under one object, and names that merely start alike, are fine.
    let out = run(&["-jr", "--keys", "lat:geo.lat,lng:geo.lng,name:geo_name", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"geo_name": "Littleton", "geo": {"lat": 53.1, "lng": -1.9}}));
}

// --- --keys joined columns ("a+b") and mismatch options ---

#[test]
fn keys_plus_joins_a_date_and_a_time_column_into_one_datetime() {
    let path = write_csv(
        "keys_join_datetime.csv",
        "event,day,start\nLaunch,19/07/2026,2:30 PM\nOpen day,21/07/2026,\nUndated,,10:00\n",
    );
    let out = run(&["-jr", "--keys", "day+start:starts_at|datetime", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"event": "Launch", "starts_at": "2026-07-19T14:30:00.000Z"}));
    assert_eq!(v[1]["starts_at"], "2026-07-21T00:00:00.000Z");
    assert!(v[2]["starts_at"].is_null());
    // the time column may be named first, and the format shapes the result
    let out = run(&["-jr", "--keys", "start+day:starts_at|datetime-simple", path.to_str().unwrap()]);
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"event": "Launch", "starts_at": "2026-07-19T14:30:00"}));
    assert_eq!(v[1]["starts_at"], "2026-07-21T00:00:00");
}

#[test]
fn keys_plus_joins_text_columns_with_a_separator_and_leaves_empty_cells_out() {
    let path = write_csv(
        "keys_join_text.csv",
        "first,middle,last,code\nAda,,Lovelace,020\nAlan,M,Turing,7946\n",
    );
    let file = path.to_str().unwrap();
    let rows = |keys: &str| {
        let out = run(&["-jr", "--keys", keys, file]);
        assert!(out.status.success(), "{keys}: {}", stderr(&out));
        parse_json(&stdout(&out))
    };
    // a space by default, under the first column's name unless renamed
    let v = rows("first+middle+last:full_name");
    assert_eq!(v[0], serde_json::json!({"full_name": "Ada Lovelace", "code": "020"}));
    assert_eq!(v[1]["full_name"], "Alan M Turing");
    assert_eq!(rows("first+last")[0]["first"], "Ada Lovelace");
    // join(...) may hold a comma or nothing at all; a dotted target nests
    assert_eq!(rows("last+first:person.name|text|join(, )")[0]["person"]["name"], "Lovelace, Ada");
    assert_eq!(rows("first+code:id|text|join()")[0]["id"], "Ada020");
    // keep_empty holds each cell's place, keep_sources leaves the joined columns in
    let v = rows("first+middle+last:full_name|text|join(-)|keep_empty|keep_sources");
    assert_eq!(v[0], serde_json::json!({"full_name": "Ada--Lovelace", "middle": "", "last": "Lovelace", "code": "020"}));
}

#[test]
fn keys_mismatch_options_send_text_in_a_number_column_elsewhere() {
    let path = write_csv(
        "keys_mismatch.csv",
        "town,population\nA,2400\nB,unknown\nC,200-400\nD,\"1,250\"\n",
    );
    let file = path.to_str().unwrap();
    let out = run(&["-jr", "--keys", "population:pop|int|notes=pop_notes|range=stats.pop_range", file]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"town": "A", "pop": 2400}));
    assert_eq!(v[1], serde_json::json!({"town": "B", "pop": null, "pop_notes": "unknown"}));
    assert_eq!(v[2], serde_json::json!({"town": "C", "pop": null, "stats": {"pop_range": [200, 400]}}));
    assert_eq!(v[3]["pop"], 1250);
    // strict alone, beside a default; with a filter it leaves the invalid rows out
    let out = run(&["-jr", "--keys", "population:pop|int|0|strict", file]);
    let v = parse_json(&stdout(&out));
    assert_eq!(v[1], serde_json::json!({"town": "B", "pop": 0}));
    let out = run(&["-jr", "--keys", "population:pop|int|strict", "--filter", "pop >= 0", file]);
    let v = parse_json(&stdout(&out));
    let towns: Vec<&str> = v.as_array().unwrap().iter().map(|r| r["town"].as_str().unwrap()).collect();
    assert_eq!(towns, ["A", "D"]);
    // in a text column "strict" is still just a default
    let out = run(&["-jr", "--keys", "population|text|strict", file]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
}

#[test]
fn keys_join_and_mismatch_options_report_what_is_wrong() {
    let path = write_csv("keys_join_errors.csv", "name,day,start,code,population\nA,2026-07-19,10:00,1,5\n");
    for (bad, expected) in [
        ("day+start+code|datetime", "two columns"),
        ("day+start|datetime|join(-)", "joining text"),
        ("day+:when", "missing beside a '+'"),
        ("population|text|notes=pop_notes", "number or boolean format"),
        ("population|int|notes=", "needs a field name"),
        ("population|int|notes=name.x,name", "both a value and the object"),
        ("population|int|0|5", "default is already"),
    ] {
        let out = run(&["-jr", "--keys", bad, path.to_str().unwrap()]);
        assert!(!out.status.success(), "{bad} should fail");
        assert!(stderr(&out).contains(expected) || stdout(&out).contains(expected), "{bad}: {}{}", stderr(&out), stdout(&out));
    }
}

#[test]
fn keys_pattern_plain_array_merges_sequential_columns() {
    let path = write_csv(
        "keys_pattern_plain_array.csv",
        "id,title,file_1,file_2,file_3\n1,Lorem ipsum,report.pdf,invoice.pdf,receipt.pdf\n",
    );
    let out = run(&["-jr", "-k", "file_[n]:files[]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(
        v[0],
        serde_json::json!({
            "id": 1, "title": "Lorem ipsum",
            "files": ["report.pdf", "invoice.pdf", "receipt.pdf"]
        })
    );
}

#[test]
fn keys_pattern_glob_star_and_empty_brackets_are_equivalent_shorthands_for_plain_array() {
    let path = write_csv(
        "keys_pattern_shorthands.csv",
        "id,title,download_1,download_2,download_3\n1,Lorem ipsum,report.pdf,invoice.pdf,receipt.pdf\n",
    );
    let expected = serde_json::json!({
        "id": 1, "title": "Lorem ipsum",
        "downloads": ["report.pdf", "invoice.pdf", "receipt.pdf"]
    });

    let out_star = run(&["-jr", "-k", "download_*:downloads[]", path.to_str().unwrap()]);
    assert!(out_star.status.success(), "stderr: {}", stderr(&out_star));
    assert_eq!(parse_json(&stdout(&out_star))[0], expected);

    let out_brackets = run(&["-jr", "-k", "download_[]:downloads[]", path.to_str().unwrap()]);
    assert!(out_brackets.status.success(), "stderr: {}", stderr(&out_brackets));
    assert_eq!(parse_json(&stdout(&out_brackets))[0], expected);
}

#[test]
fn keys_pattern_plain_array_drops_blank_sequential_slots() {
    // download_2 is blank -- a CSV blank is Value::String(""), never a genuine null, so
    // this specifically exercises the empty-string check, not just the null one.
    let path = write_csv("keys_pattern_blank_slot.csv", "title,download_1,download_2\nTitle 1,file-1.pdf,\n");
    let out = run(&["-jr", "-k", "download_[n]:downloads[]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "Title 1", "downloads": ["file-1.pdf"]}));
}

#[test]
fn keys_pattern_plain_array_stays_empty_not_absent_when_every_slot_is_blank() {
    let path = write_csv(
        "keys_pattern_all_blank.csv",
        "title,download_1,download_2\nTitle A,,\n",
    );
    let out = run(&["-jr", "-k", "download_[n]:downloads[]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "Title A", "downloads": []}));
}

#[test]
fn exclude_null_flag_drops_null_keys_but_leaves_real_values_and_other_rows_alone() {
    let path = write_csv(
        "exclude_null.csv",
        "title,status\nTitle 1,maybe\nTitle 2,yes\nTitle 3,no\nTitle 4,maybe\n",
    );
    // long form
    let out = run(&["-jr", "-k", "status|truthy", "--exclude-null", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "Title 1"}));
    assert_eq!(v[1], serde_json::json!({"title": "Title 2", "status": true}));
    assert_eq!(v[2], serde_json::json!({"title": "Title 3", "status": false}));
    assert_eq!(v[3], serde_json::json!({"title": "Title 4"}));

    // short form -X gives identical output
    let out_short = run(&["-jr", "-k", "status|truthy", "-X", path.to_str().unwrap()]);
    assert!(out_short.status.success(), "stderr: {}", stderr(&out_short));
    assert_eq!(parse_json(&stdout(&out_short)), v);
}

#[test]
fn without_exclude_null_flag_null_keys_are_still_emitted() {
    let path = write_csv("no_exclude_null.csv", "title,status\nTitle 1,maybe\nTitle 2,yes\n");
    let out = run(&["-jr", "-k", "status|truthy", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "Title 1", "status": null}));
}

#[test]
fn skip_in_the_default_slot_leaves_a_column_out_where_it_is_empty() {
    let path = write_csv(
        "keys_skip.csv",
        "title,code,max_height,qty\nA,x1,1.23456789,5\nB,,n/a,\nC,x3,0,0\n",
    );
    // no -X: only the two columns marked [skip] are left out, and each by its own type
    let out = run(&["-jr", "-k", "code|text|[skip],max_height|d6|[skip],qty|int", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "A", "code": "x1", "max_height": 1.234568, "qty": 5}));
    // blank text goes, and so does a number column holding "n/a"; qty was not marked
    assert_eq!(v[1].get("code"), None);
    assert_eq!(v[1].get("max_height"), None);
    assert!(v[1].get("qty").is_some());
    // zero is a number
    assert_eq!(v[2], serde_json::json!({"title": "C", "code": "x3", "max_height": 0.0, "qty": 0}));
}

#[test]
fn keep_and_a_default_hold_a_column_against_exclude_null() {
    let path = write_csv("keys_keep.csv", "title,code,qty,notes,status\nA,,,,maybe\n");
    let out = run(&["-jrX", "-k", "code|text|[keep],qty|int|0,status|truthy|[keep]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    // text is kept as an empty string, so code.length can be read
    assert_eq!(v[0]["code"], serde_json::json!(""));
    assert_eq!(v[0]["status"], serde_json::json!(null));
    assert_eq!(v[0]["qty"], serde_json::json!(0));
    // notes has no override: -X drops it
    assert_eq!(v[0].get("notes"), None);
}

#[test]
fn omit_in_the_default_slot_leaves_out_null_but_not_an_empty_string() {
    let path = write_csv("keys_omit.csv", "title,code,status\nA,,maybe\n");
    let out = run(&["-jr", "-k", "code|text|[omit],status|truthy|[omit]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "A", "code": ""}));
}

#[test]
fn skip_applies_to_every_column_of_a_placeholder_pattern() {
    let path = write_csv("keys_skip_pattern.csv", "title,sales_de,sales_fr\nA,10,\nB,,\n");
    let out = run(&["-jr", "-k", "sales_{cc}:sales.{cc}|int|[skip]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({"title": "A", "sales": {"de": 10}}));
    // nothing to hold: the object is not started
    assert_eq!(v[1], serde_json::json!({"title": "B"}));
}

#[test]
fn keys_pattern_object_nests_by_captured_string_key() {
    let path = write_csv(
        "keys_pattern_object.csv",
        "id,sales_north_west,sales_north_east,sales_south_west,sales_south_east\n1,567,657,394,763\n",
    );
    let out = run(&["-jr", "-k", "sales_{region}:sales.{region}", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(
        v[0]["sales"],
        serde_json::json!({"north_west": 567, "north_east": 657, "south_west": 394, "south_east": 763})
    );
}

#[test]
fn keys_pattern_array_inner_object_types_the_capture_as_integer() {
    let path = write_csv("keys_pattern_array.csv", "country,sales_2024,sales_2025\nUSA,888,999\n");
    let out = run(&["-jr", "-k", "sales_[year]:sales[].{year}{amount}", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(
        v[0]["sales"],
        serde_json::json!([{"year": 2024, "amount": 888}, {"year": 2025, "amount": 999}])
    );
}

#[test]
fn keys_pattern_array_inner_object_with_differently_named_capture_and_fields() {
    // Same grammar as the year/amount case, just different literal names -- confirms
    // the mechanism is genuinely general, not special-cased around specific names.
    let path = write_csv("keys_pattern_id_name.csv", "title,file_1,file_2\nLorem ipsum,doc-1.odt,doc-2.odt\n");
    let out = run(&["-jr", "-k", "file_[id]:files[].{id}{name}", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(
        v[0]["files"],
        serde_json::json!([{"id": 1, "name": "doc-1.odt"}, {"id": 2, "name": "doc-2.odt"}])
    );
}

#[test]
fn keys_pattern_can_be_mixed_with_ordinary_exact_entries() {
    let path = write_csv("keys_pattern_mixed.csv", "id,title,file_1,file_2\n1,Lorem ipsum,report.pdf,invoice.pdf\n");
    let out = run(&["-jr", "-k", "id:record_id|int,file_[n]:files[]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["record_id"], 1);
    assert_eq!(v[0]["files"], serde_json::json!(["report.pdf", "invoice.pdf"]));
}

#[test]
fn keys_pattern_works_against_xlsx_too_not_just_csv() {
    use rust_xlsxwriter::Workbook;
    let path = std::env::temp_dir().join("keys_pattern.xlsx");
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet().set_name("Sheet1").unwrap();
    sheet.write_string(0, 0, "id").unwrap();
    sheet.write_string(0, 1, "file_1").unwrap();
    sheet.write_string(0, 2, "file_2").unwrap();
    sheet.write_number(1, 0, 1.0).unwrap();
    sheet.write_string(1, 1, "report.pdf").unwrap();
    sheet.write_string(1, 2, "invoice.pdf").unwrap();
    workbook.save(&path).unwrap();

    let out = run(&["-jr", "-k", "file_[n]:files[]", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0]["files"], serde_json::json!(["report.pdf", "invoice.pdf"]));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn keys_pattern_with_an_invalid_target_shape_errors_clearly_instead_of_silently_doing_nothing() {
    let path = write_csv("keys_pattern_invalid.csv", "id,file_1,file_2\n1,report.pdf,invoice.pdf\n");
    // array-open not followed by a brace-group -- not a supported shape
    let out = run(&["-jr", "-k", "file_[n]:files[].region", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("not a recognised placeholder pattern"),
        "got: {}",
        stderr(&out)
    );
}

#[test]
fn keys_suppression_by_natural_snake_cased_header_key() {
    let path = write_csv("suppress_natural.csv", "id,title,colour\n1,Widget,red\n2,Gadget,blue\n");
    let out = run(&["-jr", "-k", "-colour", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "id": 1, "title": "Widget" }));
    assert_eq!(v[1], serde_json::json!({ "id": 2, "title": "Gadget" }));
}

#[test]
fn keys_suppression_by_a1_letter_case_insensitive() {
    let path = write_csv("suppress_a1.csv", "id,title,colour,notes\n1,Widget,red,ok\n");
    let out = run(&["-jrA", "-k", "-D", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "a": 1, "b": "Widget", "c": "red" }));
}

#[test]
fn keys_suppression_by_a1_letter_via_lowercase_a_alias() {
    let path = write_csv("suppress_a1_alias.csv", "id,title,colour,notes\n1,Widget,red,ok\n");
    let out = run(&["-jra", "-k", "-d", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "a": 1, "b": "Widget", "c": "red" }));
}

#[test]
fn keys_suppression_by_r1c1_plain_number() {
    let path = write_csv("suppress_r1c1_number.csv", "id,title,colour,notes\n1,Widget,red,ok\n");
    let out = run(&["-jrR", "-k", "-4", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "c01": 1, "c02": "Widget", "c03": "red" }));
}

#[test]
fn keys_suppression_by_r1c1_zero_padded_key() {
    let path = write_csv("suppress_r1c1_padded.csv", "id,title,colour,notes\n1,Widget,red,ok\n");
    let out = run(&["-jrR", "-k", "-c04", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "c01": 1, "c02": "Widget", "c03": "red" }));
}

#[test]
fn keys_suppression_unmatched_identifier_is_silently_ignored() {
    let path = write_csv("suppress_unmatched.csv", "id,title\n1,Widget\n");
    let out = run(&["-jr", "-k", "-doesnotexist", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stderr(&out).is_empty());
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "id": 1, "title": "Widget" }));
}

#[test]
fn keys_suppression_can_be_combined_with_a_placeholder_pattern_and_an_ordinary_override() {
    let path = write_csv(
        "suppress_combined.csv",
        "id,title,colour,file_1,file_2\n1,Widget,red,a.pdf,b.pdf\n",
    );
    let out = run(&["-jr", "-k", "-colour,file_[n]:files[],id:record_id|int", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(
        v[0],
        serde_json::json!({ "record_id": 1, "title": "Widget", "files": ["a.pdf", "b.pdf"] })
    );
}

#[test]
fn filter_flag_and_logic_on_mapped_fields() {
    let path = write_csv(
        "filter_and.csv",
        "first_name,last_name,age\nAmos,Santos,25\nBob,Smith,30\nAlice,Jones,16\nCarol,Santos,40\n",
    );
    let out = run(&["-jr", "--filter", "first_name ILIKE 'a%' and last_name  ILIKE '%os' ", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["first_name"], "Amos");
}

#[test]
fn filter_flag_or_logic_on_mapped_fields() {
    let path = write_csv(
        "filter_or.csv",
        "first_name,last_name,age\nAmos,Santos,25\nBob,Smith,30\nAlice,Jones,16\nCarol,Santos,40\n",
    );
    let out = run(&["-jr", "--filter", "first_name ILIKE 'a%'  or last_name  ILIKE '%os' ", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    let names: Vec<&str> = v.as_array().unwrap().iter().map(|r| r["first_name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["Amos", "Alice", "Carol"]);
}

#[test]
fn filter_flag_and_with_nested_or_logic_on_mapped_fields() {
    let path = write_csv(
        "filter_and_or.csv",
        "first_name,last_name,age\nAmos,Santos,25\nBob,Smith,30\nAlice,Jones,16\nCarol,Santos,40\n",
    );
    let out = run(&[
        "-jr", "--filter", "(first_name ILIKE 'a%' or last_name  ILIKE '%os' ) and age>=18",
        path.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    let names: Vec<&str> = v.as_array().unwrap().iter().map(|r| r["first_name"].as_str().unwrap()).collect();
    // Alice matches the OR (starts with 'a') but fails age >= 18, so she's excluded
    assert_eq!(names, vec!["Amos", "Carol"]);
}

#[test]
fn filter_flag_unbalanced_parens_is_a_clear_error_not_silently_accepted() {
    let path = write_csv("filter_bad_syntax.csv", "first_name\nAmos\n");
    let out = run(&["-jr", "--filter", "first_name ILIKE 'a%' )", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("invalid --filter"), "got: {}", stderr(&out));
}

#[test]
fn filter_flag_does_not_extend_the_max_row_scan_cap() {
    let path = write_csv(
        "filter_cap.csv",
        "first_name,age\nBob,16\nAmos,25\nCarol,40\n",
    );
    let out = run(&["-jr", "-m", "1", "--filter", "age >= 18", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert!(v.as_array().unwrap().is_empty(), "the only scanned row (Bob, 16) doesn't match, and -m must not extend the scan to compensate");
}

#[test]
fn limit_flag_caps_matching_rows_not_scanned_rows() {
    // Three rows match the filter; -L 2 should stop collecting after the first two
    // matches, unlike -m which bounds how many rows are *scanned* regardless of match.
    let path = write_csv(
        "limit_flag.csv",
        "first_name,age\nBob,16\nAmos,25\nCarol,40\nDana,50\n",
    );
    let out = run(&["-jr", "-L", "2", "--filter", "age >= 18", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["first_name"], "Amos");
    assert_eq!(rows[1]["first_name"], "Carol");
}

#[test]
fn limit_flag_composes_with_max_scan_cap() {
    // -m 1 bounds scanning to the first data row -- even though -L 5 would allow up to
    // five matches, only one row is ever scanned, so at most one can be captured.
    let path = write_csv(
        "limit_and_max.csv",
        "first_name,age\nAmos,25\nCarol,40\nDana,50\n",
    );
    let out = run(&["-jr", "-m", "1", "-L", "5", "--filter", "age >= 18", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v.as_array().unwrap().len(), 1, "-m's scan cap should still apply even though -L alone would have allowed more");
}

#[test]
fn limit_flag_without_a_filter_caps_the_plain_row_count() {
    let path = write_csv(
        "limit_flag_no_filter.csv",
        "first_name,age\nBob,16\nAmos,25\nCarol,40\n",
    );
    let out = run(&["-jr", "-L", "2", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v.as_array().unwrap().len(), 2);
}

#[test]
fn tsv_files_split_on_tab_delimiter() {
    // Regression test for a one-character typo in the library (b't' instead of b'\t')
    // that made TSV files split on the literal letter 't' instead of an actual tab --
    // TSV is the default copy/paste format from spreadsheet apps, so this matters.
    let path = write_csv("tab_delimiter.tsv", "sku\tname\nSKU001\tWidget\nSKU002\tGadget\n");
    let out = run(&["-jr", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "sku": "SKU001", "name": "Widget" }));
    assert_eq!(v[1], serde_json::json!({ "sku": "SKU002", "name": "Gadget" }));
}

#[test]
fn skip_cols_range_excludes_columns_inclusive() {
    let path = write_csv(
        "skip_cols_range.csv",
        "id,title,width,height,depth,colour\n1,Widget,10,20,30,red\n",
    );
    let out = run(&["-jr", "-K", "width..depth", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "id": 1, "title": "Widget", "colour": "red" }));
}

#[test]
fn skip_cols_list_keeps_columns_in_between() {
    let path = write_csv(
        "skip_cols_list.csv",
        "id,width,height,depth\n1,10,20,30\n",
    );
    let out = run(&["-jr", "-K", "width,depth", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "id": 1, "height": 20 }));
}

#[test]
fn skip_cols_reversed_range_is_a_clear_error() {
    let path = write_csv("skip_cols_reversed.csv", "id,width,height,depth\n1,10,20,30\n");
    let out = run(&["-jr", "-K", "depth..width", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("reverse the range"), "got: {}", stderr(&out));
}

#[test]
fn skip_cols_unknown_range_endpoint_is_a_clear_error() {
    let path = write_csv("skip_cols_unknown.csv", "id,width\n1,10\n");
    let out = run(&["-jr", "-K", "width..nosuch", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("not found"), "got: {}", stderr(&out));
}

#[test]
fn skip_cols_dollar_wildcard_removes_a_field_from_every_array_item() {
    let path = write_csv(
        "skip_cols_dollar.csv",
        "id,line1_1,admin2_1,line1_2,admin2_2\n1,1 Road,Countyshire,2 Street,Othercounty\n",
    );
    let out = run(&[
        "-jr", "-k", "line1_[n]:addresses[].{n}{line1},admin2_[n]:addresses[].{n}{admin2}",
        "-K", "addresses.$.admin2",
        path.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(
        v[0]["addresses"],
        serde_json::json!([{"n": 1, "line1": "1 Road"}, {"n": 2, "line1": "2 Street"}])
    );
}

#[test]
fn skip_cols_can_combine_range_list_and_plain_forms_in_one_flag() {
    let path = write_csv(
        "skip_cols_mixed.csv",
        "id,title,width,height,depth,colour,notes\n1,Widget,10,20,30,red,fragile\n",
    );
    let out = run(&["-jr", "-K", "width..depth,notes", path.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = parse_json(&stdout(&out));
    assert_eq!(v[0], serde_json::json!({ "id": 1, "title": "Widget", "colour": "red" }));
}

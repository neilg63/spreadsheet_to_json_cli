use std::str::FromStr;

use clap::Parser;
use spreadsheet_to_json::heck::ToSnakeCase;
use spreadsheet_to_json::serde_json::{Number, Value};
use spreadsheet_to_json::{FieldNameMode, KeySegment};
use spreadsheet_to_json::{is_truthy::*, options::{Column, Combine, CombineMode, DateTimeMode, EmptyOutput, Mismatch, OptionSet}, Format, ReadMode};
use simple_string_patterns::{SimpleMatch, StripCharacters};
use to_segments::ToSegments;

const DEFAULT_MAX_FOR_PREVIEW: u32 = 10;

/// Command line arguments configuration
#[derive(Parser, Debug)]
#[clap(
  author,
  version,
  about,
  long_about = "Converts spreadsheets (xlsx, xlsm, xls, xlsb, ods) and CSV/TSV files to JSON, \
    JSON Lines, or plain text, with control over which sheet(s), rows, columns, and field \
    names/types come out the other end. Designed to pipe straight into jq/yq -- see \
    https://github.com/neilg63/spreadsheet_to_json_cli for the full README.",
  after_help = "EXAMPLES:\n    \
    spread-cli sales.xlsx                        Read the first sheet as JSON\n    \
    spread-cli sales.xlsx -s Q1 -r               Just the rows from the sheet named \"Q1\"\n    \
    spread-cli sales.xlsx -n 2                    Read the 2nd sheet (1-based)\n    \
    spread-cli big.csv -d -o out.jsonl            Stream a large CSV to a JSONL file in the background\n    \
    spread-cli workbook.xlsx -px --json | jq .columns   Structural overview of every worksheet\n\n\
    Run with no arguments (or no PATH) to see this help again."
)]
pub struct Args {

  #[clap(help = "Path to the source spreadsheet or CSV/TSV file")]
  pub path: Option<String>,

  #[clap(
    short = 'p', long, value_parser, default_value_t = false,
    help = "Sample rows from every worksheet (multi-sheet mode), not just the selected one",
    long_help = "Switches to multi-sheet mode and samples up to --max/-m rows (default 10) \
      from *every* worksheet, not just the selected one -- --sheet/--index/--number are \
      ignored in this mode. Field names for every sheet come back in a top-level \"columns\" \
      map instead of a single \"fields\" array; each worksheet's own row count and rows live \
      under \"data\", one block per sheet."
  ) ]
  pub preview: bool,

  #[clap(short = 'r', long, value_parser, default_value_t = false, help = "Output just the data rows, as a JSON array, with no metadata wrapper") ]
  pub rows: bool,

  #[clap(short = 'l', long, value_parser, default_value_t = false, help = "Output JSON Lines: one compact JSON object per row, no surrounding array (implies --rows)") ]
  pub lines: bool,

  #[clap(
    short = 'x', long = "overview", alias = "exclude-cells", value_parser, default_value_t = false,
    help = "Structural overview only: sheet names, row counts, field names -- no cell values",
    long_help = "Drops row *data* from the result while keeping a structural overview with \
      sheet names, row counts, column/field names -- with no actual cell values. Alone, it \
      just omits an always-empty \"data\" array from --json output for the single selected \
      sheet. Combined with --preview (-xp), it surveys the whole workbook: every sheet's \
      name, field names (\"columns\"), and row count (\"row_counts\"), with zero cell data \
      -- handy for large multi-sheet files (e.g. statistics-agency spreadsheets) where you \
      want to see what's in the file before deciding what to pull out of it. (Also accepted \
      as --exclude-cells, its original, more literal name.)"
  ) ]
  pub exclude_cells: bool,

  #[clap(short = 'j', long, value_parser, default_value_t = false, help = "Format JSON output as indented, multi-line JSON") ]
  pub json: bool,

  #[clap(short, long, value_parser, help = "Sheet name to select (case-insensitive, ignores spaces/punctuation); falls back to the first sheet if unmatched") ]
  pub sheet: Option<String>,

  #[clap(
    short = 'n', long, value_parser, conflicts_with = "index",
    help = "Sheet number, 1-based",
    long_help = "Sheet number, 1-based (1 is the first sheet). Equivalent to --index but \
      1-based, for matching how you'd count sheets off in a spreadsheet app (\"the 3rd \
      sheet\") without the usual off-by-one. `-n 1` is the same as `-i 0` (or `-s sheet1`, \
      if the first sheet happens to be named \"sheet1\"). Cannot be combined with --index."
  ) ]
  pub number: Option<u32>,

  #[clap(
    short, long, value_parser,
    help = "Maximum number of rows to return (per sheet, when combined with --preview)",
    long_help = "Maximum number of rows to *scan* (per sheet, when combined with \
      --preview) -- keeps scanning up to this many rows regardless of how many pass \
      --filter, which suits pagination/batch processing (fetch the next N raw rows, a \
      stable count each call). To cap how many *matching* rows come back instead, use \
      --limit/-L."
  ) ]
  pub max: Option<u32>,

  #[clap(
    short = 'L', long, value_parser,
    help = "Maximum number of matching rows to return, e.g. combined with --filter",
    long_help = "Maximum number of matching rows to return -- distinct from -m/--max, \
      which bounds how many rows are *scanned* regardless of how many match. Scanning \
      stops as soon as this many rows have matched (or, with no --filter, simply been \
      read as data), so --limit is the right choice for \"give me the first N results\"; \
      --max is the right choice for pagination/batch processing. The two compose when \
      both are set -- whichever bound is hit first wins."
  ) ]
  pub limit: Option<u32>,

  #[clap(
    short = 't', long, value_parser, conflicts_with = "header_index",
    help = "Header row number, 1-based (1 is the first row) -- if the headers aren't on the first row",
    long_help = "Header row number, 1-based (1 is the first row), if the headers aren't \
      on the first row. Equivalent to --header-index but 1-based, for matching the row \
      numbers you'd see in a spreadsheet app. `-t 1` is the same as `--header-index 0` \
      (both mean \"the first row\"). Cannot be combined with --header-index. If neither \
      is given, the header row is guessed automatically from the sheet's own layout \
      (title/notes rows are detected and skipped)."
  ) ]
  pub top: Option<u32>,
  #[clap(
    short = 'b', long, value_parser, conflicts_with = "body_index",
    help = "Row number, 1-based, where actual data begins -- if there's a gap below the header row",
    long_help = "Row number, 1-based, where actual data begins, if there's a gap below \
      the header row -- e.g. a blank or subtitle row before the real data starts. Rows \
      between the header row and this one are skipped entirely -- neither captured as \
      headers nor as data. Equivalent to --body-index but 1-based. Defaults to \
      immediately after the header row when unset. Setting it equal to the header row is \
      valid -- e.g. a CSV with predefined/external headers (via --keys) and \
      --omit-header, where no line is consumed as a header at all; only a value strictly \
      before the header row is rejected and falls back to the default. Cannot be \
      combined with --body-index."
  ) ]
  pub body_start: Option<u32>,

  #[clap(long, value_parser, default_value_t = false, help = "Skip the header row; assign fallback keys (a, b, c... or c01, c02... -- see --colstyle) instead") ]
  pub omit_header: bool, // no short flag: -o is --output's

  #[clap(
    short = 'k', long, value_parser, allow_hyphen_values = true,
    help = "Column overrides: source_key[:new_key][|format[|default]], comma-separated; \"[skip]\", \"[omit]\" or \"[keep]\" as the default say what to do where the column is empty; a leading \"-\" (e.g. \"-colour\") suppresses that column instead",
    long_help = "Comma-separated list of column overrides, each in the form \
      source_key[:new_key][|format[|default]]. source_key is matched against the column's \
      natural (auto-detected, snake_cased) header key wherever that column actually is, so \
      you only need to list the columns you want to change; an unmatched source_key is \
      silently ignored. Omit :new_key to change only the format/default and keep the \
      natural name. Examples: \"start_date|date\" casts start_date to a date; \
      \"start_date:start|date\" also renames it to start; \"a:b|int,c:d|text\" mixes \
      multiple overrides in one value. Three words in square brackets go where the \
      default goes, to say what happens where the column is empty in place of filling \
      it: \"[skip]\" leaves the column out of the row (\"max_height|d6|[skip]\" writes \
      max_height only where the cell holds a number, \"code|text|[skip]\" only where it \
      holds text); \"[omit]\" leaves it out only where it is null after conversion, so \
      an empty string stays; \"[keep]\" writes it even where -X/--exclude-null would \
      drop it. -X also passes by any column that has a default. A dotted new_key nests the value, e.g. \
      \"lat:geo.lat,lng:geo.lng\" yields {\"geo\": {\"lat\": ..., \"lng\": ...}}. \
      Columns named with \"+\" between them are read as one field: \
      \"day+start:starts_at|datetime\" makes one datetime of a date column and a time \
      column, and \"first+last:name\" joins text with a space (\"|join(, )\" after the \
      format changes what goes between, \"|keep_empty\" keeps the place of empty cells, \
      \"|keep_sources\" leaves the joined columns in the row). In a number or true/false \
      column, \"|strict\" after the format stops text being read as a value, \
      \"|notes=key\" sends such text to another field and \"|range=key\" sends two \
      numbers such as \"200-400\" to another field as a list, e.g. \
      \"population|int|notes=pop_notes|range=pop_range\". \
      An entry starting with \"-\" suppresses that \
      column outright, e.g. \"-colour\" (matched against the natural header key, or the \
      A1 letter/R1C1 number in --a1/--r1c1 mode -- \"-d\" or \"-4\"); \
      multiple suppressions can be comma-separated with everything else, e.g. \
      \"-colour,start_date|date\"."
  ) ]
  pub keys: Option<String>,

  #[clap(
    short = 'f', long, value_parser,
    help = "Drop rows that don't match a SQL-like boolean expression, e.g. \"age >= 18 and name ILIKE 'a%'\"",
    long_help = "Comma-free SQL-like boolean expression: field names match the row's \
      *final* keys (after any --keys renames), matched against a literal or quoted \
      string with =, !=/<>, >, >=, <, <=, LIKE/ILIKE (case-insensitive, with SQL % \
      wildcards -- a leading and/or trailing % only, not one in the middle), combined \
      with AND/OR (AND binds tighter, override with parentheses) and negated with NOT. \
      Examples: \"first_name ILIKE 'a%' and last_name ILIKE '%os'\", \
      \"(first_name ILIKE 'a%' or last_name ILIKE '%os') and age >= 18\". A row missing \
      the field entirely does not match. Rows are filtered before --exclude-null runs, \
      and the row still counts toward -m/--max's scan cap either way -- --max bounds how \
      many rows are read, not how many pass the filter. To cap how many matching rows \
      come back instead, use --limit/-L."
  ) ]
  pub filter: Option<String>,

  #[clap(
    short = 'K', long = "skip-cols", value_parser,
    help = "Comma-separated columns/nested paths to drop from output, e.g. \"width..depth\" or \"addresses.$.admin2\"",
    long_help = "Comma-separated list of columns or nested output paths to drop, in three forms:\n\
      - \"width..depth\" -- every column between the two (inclusive), by position in the \
      sheet's natural left-to-right order. The endpoints may be natural keys, or A1 \
      letters/R1C1 numbers in -A/-R mode, same identifiers --keys \"-name\" suppression \
      accepts. An endpoint that doesn't resolve, or a range given in reverse order \
      (the end column comes before the start column), is a clear error, not a silent \
      guess.\n\
      - \"width,depth\" -- just those two columns, independently -- equivalent to \
      --keys \"-width,-depth\", without needing the leading \"-\" (every entry here is \
      already a suppression).\n\
      - \"size.depth\" / \"addresses.$.admin2\" -- dot-separated nested output paths, \
      removed from the *final* row shape (after any --keys nesting), independent of \
      which source column produced them. \"$\" recurses into every item of an array \
      instead of matching a literal key. An unmatched or malformed nested path is \
      silently ignored, same as an unmatched plain column name."
  ) ]
  pub skip_cols: Option<String>,

  #[clap(
    short = 'X', long = "exclude-null", value_parser, default_value_t = false,
    help = "Drop the keys of empty cells (null or empty text) from the output",
    long_help = "Drop any key whose cell was empty from the output, recursively through \
      nested objects/arrays too, instead of emitting \"key\": null or \"key\": \"\". \
      Empty means JSON null (nothing there, or nothing readable as the column's format) \
      or an empty string, which is what an empty text cell reads as. A string of spaces, \
      0 and false are values and are kept. A column given a default in --keys, or marked \
      \"[keep]\" there, is always written. Off by default; existing output is unchanged \
      unless this is set."
  ) ]
  pub exclude_null: bool,

  #[clap(
    short = 'c', long, value_parser,
    help = "Fallback naming style for columns with no usable header: a1 or c01[:mode]",
    long_help = "Overrides the fallback column-naming convention for columns without a \
      usable header, in the form style[:mode]. style is a1 for spreadsheet-style letters \
      (a, b, ... z, aa, ab, ...) or c01/n/r1/r1c1 for zero-padded numbers (c01, c02, ...). \
      mode controls whether this replaces *every* column's name (\"all\", or the default \
      when :mode is omitted) or only fills in for columns lacking a real header (anything \
      else, e.g. \"a1:auto\")."
  ) ]
  pub colstyle: Option<String>,

  #[clap(
    short = 'A', long, short_alias = 'a', value_parser, default_value_t = false,
    help = "Shorthand for --colstyle a1 -- every column named by its spreadsheet-style letter (a, b, ... z, aa, ab, ...) instead of its snake_cased header text",
    long_help = "Shorthand for --colstyle a1, useful for --keys overrides that match by \
      column letter rather than the natural snake_cased header (e.g. \"b:sales.north\" \
      instead of needing the header's own text). -a is an alias. Ignored if --colstyle \
      is also given explicitly -- that always takes precedence over this shorthand."
  ) ]
  pub a1: bool,

  #[clap(
    short = 'R', long = "r1c1", value_parser, default_value_t = false,
    help = "Shorthand for --colstyle c01 -- every column named by its zero-padded number (c01, c02, ...) instead of its snake_cased header text",
    long_help = "Shorthand for --colstyle c01, useful for --keys overrides that match by \
      column number rather than the natural snake_cased header. -r already means --rows, \
      hence the capital -R here. Ignored if --colstyle is also given explicitly -- that \
      always takes precedence over this shorthand."
  ) ]
  pub r1c1: bool,

  #[clap(
    short = 'd', long, value_parser, default_value_t = false,
    help = "Stream rows to a JSONL export file instead of returning them directly (for large files)",
    long_help = "For large files: streams rows straight to a .jsonl file one at a time \
      rather than holding them all in memory. The file defaults to a random-UUID filename \
      under EXPORT_FILE_DIRECTORY (a .env variable, default ./); use --output/-o to name it \
      yourself. On Linux and macOS, this also hands the export off to a detached background \
      process and returns control to the shell immediately; on Windows it falls back to the \
      same in-process, streamed-but-blocking behavior, still memory-efficient, just not \
      backgrounded."
  ) ]
  pub deferred: bool,

  #[clap(short = 'o', long, value_parser, help = "Export file path for --deferred (overrides the random UUID filename); has no effect without --deferred") ]
  pub output: Option<String>,

    // Indexed options
  #[clap(short, long, value_parser, default_value_t = 0, help = "Sheet index, 0-based (0 is the first sheet), same as --number but 0-based") ]
  pub index: u32,
  #[clap(
    long, value_parser,
    help = "Header row index, 0-based (0 is the first row) -- same as --top but 0-based",
    long_help = "Header row index, 0-based (0 is the first row), if the headers aren't \
      on the first row. Equivalent to --top but 0-based -- this is the raw value passed \
      straight through to the underlying library's OptionSet.header_row. Cannot be \
      combined with --top. If neither is given, the header row is guessed automatically \
      from the sheet's own layout (title/notes rows are detected and skipped)."
  ) ]
  pub header_index: Option<u32>,

  #[clap(
    long, value_parser, conflicts_with = "body_start",
    help = "Row index, 0-based, where actual data begins -- same as --body-start but 0-based",
    long_help = "Row index, 0-based, where actual data begins -- same as --body-start but \
      0-based. This is the raw value passed straight through to the underlying library's \
      OptionSet.data_row_index. Cannot be combined with --body-start."
  ) ]
  pub body_index: Option<u32>,

  #[clap(long, value_parser, default_value_t = false, help = "Print processing time, and extra diagnostic detail on error") ]
  pub debug: bool,

  #[clap(long, value_parser, default_value_t = false, help = "Format date-time columns as dates only, with no time component") ]
  pub date_only: bool,

  #[clap(long, value_parser, default_value_t = false, help = "Format date-time columns as times only, with no date component (--date-only wins if both are set)") ]
  pub time_only: bool,

  #[clap(long, value_parser, default_value_t = false, help = "Format date-time columns as hours:minutes only, discarding seconds and any date component (--date-only/--time-only win if set too)") ]
  pub hm_only: bool,

  #[clap(long, value_parser, default_value_t = false, help = "Format date-time columns without milliseconds or a trailing Z, e.g. 2026-07-18T18:07:34 (--date-only/--time-only/--hm-only win if set too)") ]
  pub simple: bool,

  #[clap(long, value_parser, default_value_t = false, help = "Parse decimal commas when converting formatted strings to numbers") ]
  pub euro_number_format: bool,

  // Internal: set when this invocation IS the detached background worker spawned by a
  // user-facing --deferred run, so it knows to do the actual (blocking, from its own
  // point of view) export work instead of spawning yet another worker. Not for direct use.
  #[clap(long, hide = true, default_value_t = false)]
  pub background_worker: bool,

}

/// Column overrides whose --keys source is a placeholder pattern (`"file_[n]"`,
/// `"sales_{region}"`) can't be resolved into real Columns yet -- doing so needs the
/// actual column headers, which from_args (synchronous, no file access) doesn't have.
/// Returned alongside the OptionSet for the caller to expand once it does (see
/// key_pattern::expand_pattern_entry), after a header-only read.
pub type PendingKeyPattern = (String, String, Format, EmptyOutput);

/// What a --keys entry's default slot says to do where the column is empty, in place of
/// a value to fill it with: `"max_height|d6|[skip]"`. `None` when the slot holds an
/// ordinary default, or nothing.
///
/// - `[skip]`: leave the column out where it holds no value of its type
/// - `[omit]`: leave it out only where it is null after conversion
/// - `[keep]`: write it even where -X/--exclude-null would drop it
fn empty_output_of(slot: Option<&String>) -> Option<EmptyOutput> {
    match slot?.trim().to_lowercase().as_str() {
        "[skip]" => Some(EmptyOutput::Skip),
        "[omit]" => Some(EmptyOutput::OmitNull),
        "[keep]" => Some(EmptyOutput::Keep),
        _ => None,
    }
}

/// A raw "-identifier" from --keys ("colname", "d", "4") -- like PendingKeyPattern,
/// can't resolve into a real Column (KeySegment::Excluded) until the real headers are
/// known, since interpreting the identifier depends on which colstyle mode is active
/// (natural key, A1 letter, or R1C1 number).
pub type PendingSuppression = String;

/// A "-K start..end" range endpoint pair -- like `PendingSuppression`, can't resolve to
/// concrete columns until the real headers (and their positions) are known.
pub type PendingRangeSuppression = (String, String);

/// The words a --keys entry may carry after its format, beside a default: how a column
/// joined from several (`"first+last:name"`) is put together, and what happens to a
/// cell that is not of the column's type.
#[derive(Debug, Default)]
struct EntryOptions {
    /// `join(, )`: what goes between the joined cells
    separator: Option<String>,
    /// `keep_empty`: empty cells keep their place in the joined text
    keep_empty: bool,
    /// `keep_sources`: the joined columns stay in the row as fields of their own
    keep_sources: bool,
    /// `strict`: text in a number or boolean column is not read as a value
    strict: bool,
    /// `notes=key`: where such text goes
    notes: Option<String>,
    /// `range=key`: where a range of two numbers ("200-400") goes
    range: Option<String>,
}

/// Formats a mismatched cell can be told apart in: the ones cast to a number or a
/// boolean (the library's own `Column::reads_strictly`).
fn takes_mismatch(fmt: &Format) -> bool {
    matches!(fmt, Format::Integer | Format::Decimal(_) | Format::Float | Format::Boolean | Format::Truthy | Format::TruthyCustom(_))
}

/// Formats that make a joined column a date and a time read as one datetime.
fn is_datetime_format(fmt: &Format) -> bool {
    matches!(fmt, Format::Date | Format::DateTime | Format::DateTimeSimple | Format::Time | Format::Hm | Format::DateTimeCustom(_))
}

/// A target field name from --keys as the path of keys it is written under.
fn target_path_of(name: &str) -> Vec<String> {
    name.split('.').map(|s| s.trim().to_snake_case()).collect()
}

/// Two entries cannot write to the same place in a row: "lat:geo,lng:geo.lng" needs geo
/// to be both a value and an object, and "lat:geo.lat,lng:geo.lat" names one nested
/// field twice. Either way one column's values would be overwritten without a word, so
/// it is refused. (Two plain targets with the same name are left alone: the library
/// tells those apart with a suffix.)
fn claim_target(claimed: &mut Vec<(Vec<String>, String)>, target_path: Vec<String>, entry: &str) -> Result<(), String> {
    for (other_path, other_entry) in claimed.iter() {
        let shared = other_path.len().min(target_path.len());
        if other_path[..shared] != target_path[..shared] {
            continue;
        }
        if other_path.len() == target_path.len() {
            if shared > 1 {
                return Err(format!("invalid --keys entry '{}': '{}' is already the target of '{}'", entry, target_path.join("."), other_entry));
            }
        } else {
            let (value, object) = if other_path.len() < target_path.len() { (other_path, &target_path) } else { (&target_path, other_path) };
            return Err(format!("invalid --keys entries '{}' and '{}': '{}' cannot be both a value and the object holding '{}'", other_entry, entry, value.join("."), object.join(".")));
        }
    }
    claimed.push((target_path, entry.to_string()));
    Ok(())
}

/// Splits `s` on `sep`, but never on a `sep` occurrence found inside a parenthesised
/// group. `--keys` already uses `,` to separate entries and `|` to separate
/// source_key/format/default within one entry -- but a `Format::Array` spec can carry a
/// custom split character of its own in parentheses (e.g. `"text[](|)"`, `"text[](,)"`),
/// which would otherwise collide with one of those same delimiters and get chopped up
/// before `Format::from_str` ever sees it.
fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' => {
                depth += 1;
                current.push(c);
            },
            ')' => {
                depth -= 1;
                current.push(c);
            },
            c if c == sep && depth <= 0 => parts.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    parts.push(current);
    parts
}

/// Everything from `--keys`/`--skip-cols` that can't resolve into real `Column`s until
/// the actual headers are known -- `from_args` is synchronous with no file access, so
/// the caller resolves these against a header-only peek first (see `main.rs`).
#[derive(Debug, Default)]
pub struct PendingResolutions {
    pub key_patterns: Vec<PendingKeyPattern>,
    pub suppressions: Vec<PendingSuppression>,
    pub range_suppressions: Vec<PendingRangeSuppression>,
}

impl PendingResolutions {
    pub fn is_empty(&self) -> bool {
        self.key_patterns.is_empty() && self.suppressions.is_empty() && self.range_suppressions.is_empty()
    }
}

pub trait FromArgs {
    fn from_args(args: &Args) -> Result<(Self, PendingResolutions), String> where Self: Sized;
}

impl FromArgs for OptionSet {
    fn from_args(args: &Args) -> Result<(Self, PendingResolutions), String> {

    // --keys entries are `source_key[:new_key][|format[|default]]`. source_key is matched
    // against each column's natural (auto-detected, snake_cased) header key, wherever that
    // column actually is -- so overriding one field out of many doesn't require padding
    // out the columns ahead of it with empty entries. A source_key that doesn't match any
    // column in the file is silently ignored (e.g. a typo, or the wrong sheet/file).
    // The key mapping (source_key[:new_key]) and the datatype override (format[|default])
    // are separated by "|", e.g. "weight_kg:weight|int" or "weight_kg|int" (no rename).
    let mut columns: Vec<Column> = vec![];
    let mut pending_key_patterns: Vec<PendingKeyPattern> = vec![];
    let mut pending_suppressions: Vec<String> = vec![];
    if let Some(k_string) = args.keys.clone() {
      let split_parts = split_top_level(&k_string, ',');
      let mut target_paths: Vec<(Vec<String>, String)> = vec![];
      let mut joined_text_keys: Vec<String> = vec![];
      for ck in split_parts {
        // split_top_level (not to_parts/to_segments) is required throughout here:
        // to_segments collapses empty segments (e.g. "weight_kg||0" would lose the empty
        // format slot entirely, silently misaligning the default onto the wrong field),
        // and a plain to_parts would also split on a "|"/"," that's actually part of a
        // Format::Array spec's own custom separator, e.g. "col|text[](|)" or
        // "col|text[](,)" -- split_top_level leaves anything inside "(...)" alone.
        let pipe_parts = split_top_level(&ck, '|');
        let key_part = pipe_parts.first().cloned().unwrap_or_default();
        let key_sub_parts = key_part.to_parts(":");
        let raw_source = key_sub_parts.first().map(|s| s.trim()).filter(|s| !s.is_empty());
        let Some(raw_source) = raw_source else {
          continue;
        };
        // "-colname"/"-d"/"-4": suppress a column outright. The identifier after the "-"
        // is resolved against the real column headers later (once they're known -- see
        // main.rs), the same way placeholder patterns are, since interpreting it (natural
        // key vs A1 letter vs R1C1 number) depends on which colstyle mode is active.
        if let Some(identifier) = raw_source.strip_prefix('-').map(|s| s.trim()).filter(|s| !s.is_empty()) {
          pending_suppressions.push(identifier.to_string());
          continue;
        }
        // A placeholder pattern ("file_[n]", "sales_{region}", "download_*") must be
        // detected on the *raw* source text -- to_snake_case (used below for the
        // ordinary case) silently strips "[", "]", "{", "}", "*" entirely (e.g.
        // "file_[n]" -> "file_n"), which would destroy the pattern before it could ever
        // be recognised.
        if (raw_source.contains('[') && raw_source.ends_with(']'))
          || (raw_source.contains('{') && raw_source.ends_with('}'))
          || (raw_source.ends_with('*') && raw_source.len() > 1) {
          let raw_target = key_sub_parts.get(1).map(|s| s.trim()).filter(|s| !s.is_empty());
          let Some(raw_target) = raw_target else {
            return Err(format!("invalid --keys entry '{}': a placeholder pattern needs an explicit target path (e.g. \"file_[n]:files[]\")", ck));
          };
          let fmt = pipe_parts.get(1)
            .map(|s| Format::from_str(s).unwrap_or(Format::Auto))
            .unwrap_or(Format::Auto);
          pending_key_patterns.push((raw_source.to_string(), raw_target.to_string(), fmt, empty_output_of(pipe_parts.get(2)).unwrap_or_default()));
          continue;
        }
        // "date+time:starts_at" joins columns: the first is the one the result is
        // written under (unless renamed), the rest are joined onto it in order and
        // leave the row
        let mut sources = raw_source.split('+').map(|s| s.to_snake_case());
        let source_key = sources.next().filter(|s| !s.is_empty());
        let joined_keys: Vec<String> = sources.collect();
        let Some(source_key) = source_key else {
          continue;
        };
        if joined_keys.iter().any(|k| k.is_empty()) {
          return Err(format!("invalid --keys entry '{}': a column name is missing beside a '+'", ck.trim()));
        }
        let raw_target = key_sub_parts.get(1)
          .map(|s| s.trim())
          .filter(|s| !s.is_empty());
        // A dotted target ("lat:geo.lat") nests the value under an object path rather
        // than being snake_cased flat into "geo_lat"; sibling columns sharing a prefix
        // ("lng:geo.lng") merge into the same object. Each segment is snake_cased like
        // an ordinary rename.
        let nested_key = match raw_target.filter(|t| t.contains('.')) {
          Some(path) => Some(KeySegment::from_dot_path_with(path, |s| s.to_snake_case()).ok_or_else(|| {
            format!("invalid --keys entry '{}': '{}' is not a valid nested path (expected e.g. \"geo.lat\")", ck, path)
          })?),
          None => None,
        };
        let new_key = raw_target
          .filter(|_| nested_key.is_none())
          .map(|s| s.to_snake_case());
        let target_path: Vec<String> = match &nested_key {
          Some(segment) => segment.to_path().split('.').map(|s| s.to_string()).collect(),
          None => vec![new_key.clone().unwrap_or_else(|| source_key.clone())],
        };
        claim_target(&mut target_paths, target_path, ck.trim())?;
        let format_slot = pipe_parts.get(1).map(|s| s.trim()).filter(|s| !s.is_empty());
        let mut fmt = format_slot
          .map(|s| Format::from_str(s).unwrap_or(Format::Auto))
          .unwrap_or(Format::Auto);
        // joined text is the cells as they are written, unless a format says otherwise
        if !joined_keys.is_empty() && format_slot.is_none() {
          fmt = Format::Text;
        }
        // After the format come a default and, in any order, the words in EntryOptions.
        // The joining words only mean anything in an entry that joins columns, and
        // "strict" in a column cast to a number or a boolean, so anywhere else they
        // are still an ordinary default.
        let mut entry_options = EntryOptions::default();
        let mut default_slot: Option<&String> = None;
        for slot in pipe_parts.iter().skip(2) {
          let word = slot.trim();
          let joining = !joined_keys.is_empty();
          if joining && word == "keep_empty" {
            entry_options.keep_empty = true;
          } else if joining && word == "keep_sources" {
            entry_options.keep_sources = true;
          } else if let Some(separator) = word.strip_prefix("join(").and_then(|rest| rest.strip_suffix(')')).filter(|_| joining) {
            entry_options.separator = Some(separator.to_string());
          } else if word == "strict" && takes_mismatch(&fmt) {
            entry_options.strict = true;
          } else if let Some(key) = word.strip_prefix("notes=") {
            entry_options.notes = Some(key.trim().to_string());
          } else if let Some(key) = word.strip_prefix("range=") {
            entry_options.range = Some(key.trim().to_string());
          } else if default_slot.is_none() {
            default_slot = Some(slot);
          } else {
            return Err(format!("invalid --keys entry '{}': '{}' is not an option, and the default is already '{}'", ck.trim(), word, default_slot.map(|s| s.trim()).unwrap_or_default()));
          }
        }
        let mismatch = if entry_options.strict || entry_options.notes.is_some() || entry_options.range.is_some() {
          if !takes_mismatch(&fmt) {
            return Err(format!("invalid --keys entry '{}': notes= and range= need a number or boolean format, e.g. \"population|int|notes=pop_notes\"", ck.trim()));
          }
          let mut mismatch = Mismatch::strict();
          for (name, key, slot) in [("notes", &entry_options.notes, &mut mismatch.notes), ("range", &entry_options.range, &mut mismatch.range)] {
            let Some(key) = key else { continue };
            *slot = Some(KeySegment::from_dot_path_with(key, |s| s.to_snake_case()).ok_or_else(|| {
              format!("invalid --keys entry '{}': {}= needs a field name, e.g. \"{}=pop_{}\"", ck.trim(), name, name, name)
            })?);
            claim_target(&mut target_paths, target_path_of(key), ck.trim())?;
          }
          Some(mismatch)
        } else {
          None
        };
        let combine = if joined_keys.is_empty() {
          None
        } else {
          let with: Vec<&str> = joined_keys.iter().map(|k| k.as_str()).collect();
          let mode = if is_datetime_format(&fmt) {
            if with.len() > 1 {
              return Err(format!("invalid --keys entry '{}': a date and a time are two columns, not {}", ck.trim(), with.len() + 1));
            }
            if entry_options.separator.is_some() || entry_options.keep_empty {
              return Err(format!("invalid --keys entry '{}': join(...) and keep_empty are for joining text, not a date and a time", ck.trim()));
            }
            CombineMode::DateTime
          } else {
            CombineMode::Text {
              separator: entry_options.separator.as_deref().unwrap_or(" ").into(),
              skip_empty: !entry_options.keep_empty,
            }
          };
          Some(Combine::new(&with, mode).keep_sources(entry_options.keep_sources))
        };
        // "[skip]", "[omit]" or "[keep]" in the default slot say what to do where the
        // column is empty, in place of a value to fall back on
        let empty_output = empty_output_of(default_slot);
        let mut default_val = None;
        if let Some(def_val) = default_slot.filter(|s| !s.is_empty() && empty_output.is_none()) {
          default_val = match fmt {
            Format::Integer => {
              let parsed = i128::from_str(def_val).map_err(|_| {
                format!("invalid --keys entry '{}': '{}' is not a valid integer default", ck, def_val)
              })?;
              let num = Number::from_i128(parsed).ok_or_else(|| {
                format!("invalid --keys entry '{}': integer default '{}' is out of range", ck, def_val)
              })?;
              Some(Value::Number(num))
            },
            Format::Boolean => {
              is_truthy_core(def_val, false).map(Value::Bool)
            },
            _ => Some(Value::String(def_val.clone()))
          };
        }

        let mut column = Column::from_source_key_with_format(&source_key, new_key.as_deref(), fmt, default_val, DateTimeMode::Full, false).set_empty_output(empty_output.unwrap_or_default());
        if nested_key.is_some() {
          column.key = nested_key;
        }
        if let Some(mismatch) = mismatch {
          column = column.set_mismatch(mismatch);
        }
        if let Some(combine) = combine {
          // the joined cells are read as written too ("020", "1.50"), unless the
          // columns stay in the row or have an entry of their own
          if matches!(combine.mode, CombineMode::Text { .. }) && !combine.keep_sources {
            joined_text_keys.extend(joined_keys.iter().cloned());
          }
          column = column.set_combine(combine);
        }
        columns.push(column);
      }
      for key in joined_text_keys {
        if !columns.iter().any(|c| c.source_key_name() == key) {
          columns.push(Column::from_source_key_with_format(&key, None, Format::Text, None, DateTimeMode::Full, false));
        }
      }
    }

    // --skip-cols/-K entries are one of: "start..end" (a positional range, resolved
    // once headers are known -- see main.rs), "name" (a plain column suppression, same
    // resolution as --keys "-name"), or "a.b.c" (a nested output path, removed from the
    // finished row directly -- no header lookup needed, so it's set immediately).
    let mut pending_range_suppressions: Vec<(String, String)> = vec![];
    let mut excluded_paths: Vec<Vec<String>> = vec![];
    if let Some(skip_string) = args.skip_cols.clone() {
      for entry in skip_string.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
          continue;
        }
        if let Some((start, end)) = entry.split_once("..") {
          let (start, end) = (start.trim(), end.trim());
          if start.is_empty() || end.is_empty() {
            return Err(format!("invalid --skip-cols range '{entry}': both a start and end column are required"));
          }
          pending_range_suppressions.push((start.to_string(), end.to_string()));
        } else if entry.contains('.') {
          let path: Vec<String> = entry.split('.').map(|s| s.trim().to_string()).collect();
          if path.iter().any(|s| s.is_empty()) {
            return Err(format!("invalid --skip-cols path '{entry}': empty segment between dots"));
          }
          excluded_paths.push(path);
        } else {
          pending_suppressions.push(entry.to_string());
        }
      }
    }

    let read_mode = if args.preview {
        ReadMode::PreviewMultiple
    } else if args.deferred {
        ReadMode::Async
    } else {
        ReadMode::Sync
    };
    let mut field_mode = FieldNameMode::AutoA1;
    // -a/--a1 is just a default for --colstyle, not a separate code path -- an explicit
    // --colstyle still wins if somehow both are given, and everything below (mode
    // parsing, r1/r1c1 handling) applies identically either way.
    let colstyle = args.colstyle.clone()
      .or_else(|| args.a1.then(|| "a1".to_string()))
      .or_else(|| args.r1c1.then(|| "c01".to_string()));
    if let Some(colstyle) = colstyle {
        let (col_key, col_mode) = colstyle.to_head_tail(":");
        if let Some(col_key) = col_key {
            // No ":mode" suffix at all (e.g. just "-c c01") means "apply to every field",
            // same as an explicit "-c c01:all" -- not "leave the default A1-auto style
            // in place", which is what a bare value used to do (silently, since matching
            // both halves of the tuple failed and the whole block was skipped).
            let override_all = col_mode.is_none_or(|m| m.starts_with_ci_alphanum("all"));
            let colkey = col_key.strip_non_alphanum();
            // r1c1 and r1 are also interpreted as c1
            let col_key = if colkey.starts_with_ci("r1") {
                "c1"
            } else {
                &colkey
            };
            field_mode = FieldNameMode::from_key(col_key, override_all);
        }
    }
    let jsonl = args.lines || read_mode.is_async();
    let selected = args.sheet.clone().map(|sheet| sheet.to_segments(","));
    let max = if args.preview {
        Some(DEFAULT_MAX_FOR_PREVIEW)
    } else {
        args.max
    };
    // --number/-n is 1-based ("the 1st sheet"); the core library only knows --index's
    // 0-based position, so this is just --number - 1 wherever it's set. --index and
    // --number are mutually exclusive (see conflicts_with above), so there's no
    // precedence to resolve between them.
    let index = match args.number {
        Some(0) => return Err("invalid --number value: sheets are numbered starting at 1".to_string()),
        Some(n) => n - 1,
        None => args.index,
    };
    // Same 1-based/0-based pairing as --number/--index, but for the header row: --top is
    // 1-based, --header-index is the library's own 0-based OptionSet.header_row directly.
    // Unlike --index (which always has a concrete default), leaving *both* unset here
    // stays None -- that's what tells the library to auto-detect the header row instead
    // of assuming row 0.
    let header_row = match (args.top, args.header_index) {
        (Some(0), _) => return Err("invalid --top value: rows are numbered starting at 1".to_string()),
        (Some(t), _) => Some((t - 1) as usize),
        (None, Some(hi)) => Some(hi as usize),
        (None, None) => None,
    };
    // --body-start (1-based) / --body-index (0-based) map to OptionSet.data_row_index the
    // same way. Unlike --index/--number, both sides are optional here -- None means
    // "unset", matching data_row_index's own Option<usize>.
    let data_row_index = match (args.body_start, args.body_index) {
        (Some(0), _) => return Err("invalid --body-start value: rows are numbered starting at 1".to_string()),
        (Some(b), _) => Some((b - 1) as usize),
        (None, Some(bi)) => Some(bi as usize),
        (None, None) => None,
    };
    // --date-only/--time-only/--hm-only are mutually exclusive row-wide defaults,
    // checked in this order of precedence when more than one is somehow set.
    let datetime_mode = if args.date_only {
        DateTimeMode::DateOnly
    } else if args.time_only {
        DateTimeMode::TimeOnly
    } else if args.hm_only {
        DateTimeMode::HmOnly
    } else if args.simple {
        DateTimeMode::Simple
    } else {
        DateTimeMode::Full
    };
    Ok((OptionSet {
        selected,
        indices: vec![index],
        path: args.path.clone(),
        max,
        limit: args.limit,
        header_row,
        data_row_index,
        // spread-cli has no --header-span flag yet -- always a single header row for now.
        header_row_span: 1,
        // spread-cli's own default UX: guess the header/data row from the sheet's layout
        // when neither --top/--header-index nor --body-start/--body-index is given,
        // rather than the library's own plain "assume row 0" default.
        detect_header: true,
        omit_header: args.omit_header,
        rows: crate::RowOptionSet {
            decimal_comma: args.euro_number_format,
            datetime_mode,
            omit_null_values: args.exclude_null,
            filter_rules: args.filter.as_deref()
                .map(crate::filter_pattern::parse_filter)
                .transpose()
                .map_err(|msg| format!("invalid --filter: {msg}"))?,
            excluded_paths,
            columns,
        },
        jsonl,
        read_mode,
        field_mode
    }, PendingResolutions {
        key_patterns: pending_key_patterns,
        suppressions: pending_suppressions,
        range_suppressions: pending_range_suppressions,
    }))
    }
}
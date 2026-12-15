//! CLI surface : `tvdocker [--daemon <name|host>] [--help|-h] [--version|-V] [<search_text>]`.
//! The positional arg pre-fills the Containers window filter.

/// Parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cli {
    /// Run the TUI, optionally pre-filling the container filter and/or
    /// selecting a Docker daemon.
    Run {
        filter: Option<String>,
        daemon: Option<String>,
    },
    /// Print the help text and exit.
    Help,
    /// Print the version and exit.
    Version,
}

/// Parse CLI arguments (program name already stripped).
pub fn parse<S: Into<String>>(args: impl IntoIterator<Item = S>) -> Result<Cli, String> {
    let args: Vec<String> = args.into_iter().map(Into::into).collect();
    let mut filter: Option<String> = None;
    let mut daemon: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--help" | "-h" => return Ok(Cli::Help),
            "--version" | "-V" => return Ok(Cli::Version),
            "--daemon" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "missing value for `--daemon` (try --help)".to_string())?;
                daemon = Some(value.clone());
            }
            s if s.starts_with("--daemon=") => {
                let value = s["--daemon=".len()..].to_string();
                if value.is_empty() {
                    return Err("missing value for `--daemon` (try --help)".to_string());
                }
                daemon = Some(value);
            }
            s if s.starts_with('-') && s != "-" => {
                return Err(format!("unknown option `{s}` (try --help)"));
            }
            s => {
                if filter.is_some() {
                    return Err(format!("unexpected extra argument `{s}`"));
                }
                filter = Some(s.to_string());
            }
        }
        i += 1;
    }
    Ok(Cli::Run { filter, daemon })
}

/// The `--help` text.
pub fn help_text() -> String {
    "tvdocker — multi-window Docker TUI\n\n\
     Usage: tvdocker [--daemon <name|host>] [--help|-h] [--version|-V] [<search_text>]\n\n\
     Arguments:\n  <search_text>            pre-fill the Containers window filter\n\n\
     Options:\n  --daemon <name|host>     Docker context name or endpoint for this run\n"
        .to_string()
}

/// The `--version` line.
pub fn version_text() -> String {
    format!("tvdocker {}\n", env!("CARGO_PKG_VERSION"))
}

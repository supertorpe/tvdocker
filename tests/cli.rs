#![forbid(unsafe_code)]
//! CLI surface tests .
use tvdocker::cli::{Cli, help_text, parse, version_text};

#[test]
fn no_args_runs_without_filter() {
    assert_eq!(
        parse(Vec::<String>::new()).unwrap(),
        Cli::Run {
            filter: None,
            daemon: None
        }
    );
}

#[test]
fn positional_arg_becomes_the_filter() {
    assert_eq!(
        parse(["web"]).unwrap(),
        Cli::Run {
            filter: Some("web".into()),
            daemon: None
        }
    );
}

#[test]
fn help_and_version_flags_short_and_long() {
    for flag in ["--help", "-h"] {
        assert_eq!(parse([flag]).unwrap(), Cli::Help);
    }
    for flag in ["--version", "-V"] {
        assert_eq!(parse([flag]).unwrap(), Cli::Version);
    }
}

#[test]
fn unknown_option_errors_with_hint() {
    let err = parse(["--nope"]).unwrap_err();
    assert!(
        err.contains("--nope") && err.contains("--help"),
        "got: {err}"
    );
}

#[test]
fn extra_positional_errors() {
    assert!(
        parse(["one", "two"]).is_err(),
        "only one positional is allowed"
    );
}

#[test]
fn help_text_documents_usage_and_filter() {
    let text = help_text();
    assert!(text.contains("Usage: tvdocker") && text.contains("search_text"));
    assert!(text.contains("--daemon"), "got: {text}");
    assert!(version_text().contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn daemon_flag_and_equals_form() {
    assert_eq!(
        parse(["--daemon", "kata"]).unwrap(),
        Cli::Run {
            filter: None,
            daemon: Some("kata".into())
        }
    );
    assert_eq!(
        parse(["--daemon=kata", "web"]).unwrap(),
        Cli::Run {
            filter: Some("web".into()),
            daemon: Some("kata".into())
        }
    );
}

#[test]
fn daemon_flag_requires_value() {
    assert!(parse(["--daemon"]).is_err());
}

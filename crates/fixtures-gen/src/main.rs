//! `jsonparity-fixtures <kind> [seed] [bytes] [--pretty] [--change-every=N]`
//! writes a fixture to stdout. Kinds: twitter, canada, citm, wide-object,
//! deep-nesting, records, mixed-array, string-heavy. `--change-every=100`
//! writes the same document with 1% of its scalar leaves changed (the other
//! half of a diff benchmark pair).

use std::io::Write as _;
use std::process::ExitCode;

use jsonparity_fixtures::{Kind, generate_changed};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pretty = args.iter().any(|a| a == "--pretty");
    let change_every = args
        .iter()
        .find_map(|a| a.strip_prefix("--change-every="))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let Some(kind) = positional.first().and_then(|k| Kind::from_name(k)) else {
        let names: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
        eprintln!(
            "usage: jsonparity-fixtures <{}> [seed] [bytes] [--pretty] [--change-every=N]",
            names.join("|")
        );
        return ExitCode::FAILURE;
    };
    let seed = positional.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let bytes = positional
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1 << 20);
    let text = generate_changed(kind, seed, bytes, pretty, change_every);
    if std::io::stdout().write_all(text.as_bytes()).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

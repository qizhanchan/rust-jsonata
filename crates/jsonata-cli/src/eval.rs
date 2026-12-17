//! `jsonata eval EXPR`: reads one JSON document from stdin and prints the
//! compact result.

use std::io::{Read, Write};
use std::process::ExitCode;

use jsonata::{Options, Session, compile};

use crate::CliConfig;

pub(crate) fn run(config: &CliConfig, expr_src: &str) -> ExitCode {
    let expr = match compile(expr_src.as_bytes()) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(1);
        }
    };
    let mut input = Vec::new();
    if std::io::stdin().read_to_end(&mut input).is_err() {
        return ExitCode::from(1);
    }
    let has_data = input
        .iter()
        .any(|c| !matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B));
    let mut session = Session::new();
    if std::env::var_os("JSONATA_POISON").is_some() {
        session.set_poison(true);
    }
    let opts = Options {
        profile: config.profile,
        globals: config.globals.as_ref(),
        ..Options::default()
    };
    let data: &[u8] = if has_data { &input } else { &[] };
    match expr.eval_json(&mut session, data, &opts) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(bytes)) => {
            let stdout = std::io::stdout();
            let mut lock = stdout.lock();
            if lock.write_all(bytes).is_err() {
                return ExitCode::from(1);
            }
            if lock.write_all(b"\n").is_err() {
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}

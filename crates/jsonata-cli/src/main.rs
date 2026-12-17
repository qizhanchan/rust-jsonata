#![forbid(unsafe_code)]
//! Command-line interface for JSONata: `batch`, `ast`, and `eval`.

mod ast;
mod batch;
mod eval;
mod protocol;

use std::process::ExitCode;

use jsonata::{Globals, Profile};

/// Options shared by all CLI subcommands.
pub(crate) struct CliConfig {
    pub(crate) profile: Profile,
    pub(crate) globals: Option<Globals>,
}

enum Command {
    Ast,
    Batch,
    Eval(String),
}

fn parse_args(args: &[String]) -> Result<(CliConfig, Command), String> {
    let mut profile = Profile::Standard;
    if let Ok(env_profile) = std::env::var("JSONATA_PROFILE")
        && env_profile.eq_ignore_ascii_case("decimal")
    {
        profile = Profile::Decimal;
    }
    let mut bindings_dir: Option<String> = None;
    let mut command: Option<String> = None;
    let mut expr: Option<String> = None;
    let mut index = 0usize;
    while let Some(arg) = args.get(index) {
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.find('=') {
                Some(pos) => (&body[..pos], Some(&body[pos + 1..])),
                None => (body, None),
            };
            if name != "profile" && name != "bindings" {
                return Err(format!("unknown flag: --{name}"));
            }
            let value = if let Some(value) = inline {
                value.to_string()
            } else {
                index += 1;
                match args.get(index) {
                    Some(value) => value.clone(),
                    None => return Err(format!("flag needs a value: --{name}")),
                }
            };
            if value.is_empty() {
                return Err(format!("empty value for --{name}"));
            }
            if name == "profile" {
                match value.to_ascii_lowercase().as_str() {
                    "standard" => profile = Profile::Standard,
                    "decimal" => profile = Profile::Decimal,
                    _ => {
                        return Err(format!(
                            "invalid --profile: {value} (want standard or decimal)"
                        ));
                    }
                }
            } else {
                bindings_dir = Some(value);
            }
            index += 1;
            continue;
        }
        if command.is_none() {
            command = Some(arg.clone());
        } else if command.as_deref() == Some("eval") && expr.is_none() {
            expr = Some(arg.clone());
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
        index += 1;
    }
    let Some(command) = command else {
        return Err("usage: jsonata ast|batch|eval".to_string());
    };
    let parsed = match command.as_str() {
        "ast" => Command::Ast,
        "batch" => Command::Batch,
        "eval" => match expr {
            Some(expr) => Command::Eval(expr),
            None => return Err("usage: jsonata eval EXPR".to_string()),
        },
        _ => return Err("usage: jsonata ast|batch|eval".to_string()),
    };
    let globals = match bindings_dir {
        Some(dir) => match Globals::load_dir(&dir) {
            Ok(globals) => Some(globals),
            Err(err) => return Err(format!("invalid --bindings: {err}")),
        },
        None => None,
    };
    Ok((CliConfig { profile, globals }, parsed))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (config, command) = match parse_args(&args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("jsonata: {message}");
            return ExitCode::from(2);
        }
    };
    match command {
        Command::Ast => ast::run(),
        Command::Batch => batch::run(&config),
        Command::Eval(expr) => eval::run(&config, &expr),
    }
}

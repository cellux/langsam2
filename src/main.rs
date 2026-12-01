//! Command-line entry point for the `langsam` executable.

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use langsam::{Error, Vm};

const USAGE: &str = "\
langsam - a small Lisp-like language

USAGE:
    langsam [OPTIONS] [SCRIPT]

OPTIONS:
    -e <EXPR>         Evaluate EXPR and exit
    -h, --help        Print this help and exit
    -V, --version     Print version information and exit
        --dump-bytecode  Compile but do not execute; print bytecode

With no SCRIPT and no -e, an interactive REPL is started.";

/// What the user asked the executable to do.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Eval { expr: String, dump: bool },
    Script { path: PathBuf, dump: bool },
    Repl,
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    let mut eval: Option<String> = None;
    let mut script: Option<PathBuf> = None;
    let mut dump = false;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--dump-bytecode" => dump = true,
            "-e" => {
                i += 1;
                let expr = args
                    .get(i)
                    .ok_or_else(|| "option -e requires an argument".to_string())?;
                if eval.is_some() {
                    return Err("option -e may only be given once".to_string());
                }
                eval = Some(expr.clone());
            }
            "--" => {
                for rest in &args[i + 1..] {
                    set_script(&mut script, rest)?;
                }
                break;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option: {other}"));
            }
            other => set_script(&mut script, other)?,
        }
        i += 1;
    }

    if let Some(expr) = eval {
        if script.is_some() {
            return Err("cannot combine -e with a SCRIPT".to_string());
        }
        return Ok(Command::Eval { expr, dump });
    }

    Ok(script.map_or(Command::Repl, |path| Command::Script { path, dump }))
}

fn set_script(script: &mut Option<PathBuf>, value: &str) -> Result<(), String> {
    if script.is_some() {
        return Err("only one SCRIPT may be given".to_string());
    }
    *script = Some(PathBuf::from(value));
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("langsam {}", langsam::VERSION);
            ExitCode::SUCCESS
        }
        Ok(Command::Eval { expr, dump }) => run_source(&expr, dump),
        Ok(Command::Script { path, dump }) => match fs::read_to_string(&path) {
            Ok(source) => run_source(&source, dump),
            Err(err) => {
                eprintln!("langsam: cannot read {}: {err}", path.display());
                ExitCode::from(1)
            }
        },
        Ok(Command::Repl) => run_repl(),
        Err(message) => {
            eprintln!("langsam: {message}");
            eprintln!("try 'langsam --help'");
            ExitCode::from(2)
        }
    }
}

fn run_source(source: &str, dump: bool) -> ExitCode {
    let mut vm = Vm::new();
    if dump {
        match vm.disassemble_str(source) {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                report(&vm, &err);
                ExitCode::from(1)
            }
        }
    } else {
        match vm.eval_str(source) {
            Ok(value) => {
                if vm.config().print_results {
                    println!("{}", vm.repr(value));
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                report(&vm, &err);
                ExitCode::from(1)
            }
        }
    }
}

fn run_repl() -> ExitCode {
    let mut vm = Vm::new();
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    let mut buffer = String::new();

    loop {
        let prompt = if buffer.is_empty() {
            "langsam> "
        } else {
            "     ... "
        };
        print!("{prompt}");
        if let Err(err) = io::stdout().flush() {
            eprintln!("langsam: {err}");
            return ExitCode::from(1);
        }

        let Some(line) = lines.next() else {
            drain_repl(&mut vm, &mut buffer);
            println!();
            return ExitCode::SUCCESS;
        };

        let line = match line {
            Ok(line) => line,
            Err(err) => {
                eprintln!("langsam: {err}");
                return ExitCode::from(1);
            }
        };

        buffer.push_str(&line);
        buffer.push('\n');
        drain_repl(&mut vm, &mut buffer);
    }
}

/// Evaluate every complete top-level form in `buffer`, printing results and
/// reporting errors without ending the session. An incomplete trailing form is
/// left in `buffer` for the next line (P13).
fn drain_repl(vm: &mut Vm, buffer: &mut String) {
    loop {
        match vm.read_prefix(buffer) {
            Ok((forms, consumed)) => {
                if forms.is_empty() {
                    if consumed > 0 {
                        buffer.drain(..consumed);
                    }
                    return;
                }
                for form in forms {
                    match vm.eval_forms(&[form]) {
                        Ok(value) => {
                            if vm.config().print_results {
                                println!("{}", vm.repr(value));
                            }
                        }
                        Err(err) => report(vm, &err),
                    }
                }
                buffer.drain(..consumed);
                if buffer.trim().is_empty() {
                    buffer.clear();
                    return;
                }
            }
            Err(err) => {
                report(vm, &err);
                buffer.clear();
                return;
            }
        }
    }
}

fn report(vm: &Vm, err: &Error) {
    match err {
        Error::Thrown(payload) => eprintln!("langsam: {}", vm.repr(*payload)),
        other => eprintln!("langsam: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_args_is_repl() {
        assert_eq!(parse_args(&[]), Ok(Command::Repl));
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse_args(&args(&["--help"])), Ok(Command::Help));
        assert_eq!(parse_args(&args(&["-h"])), Ok(Command::Help));
        assert_eq!(parse_args(&args(&["--version"])), Ok(Command::Version));
        assert_eq!(parse_args(&args(&["-V"])), Ok(Command::Version));
    }

    #[test]
    fn eval_takes_one_argument() {
        assert_eq!(
            parse_args(&args(&["-e", "(+ 1 2)"])),
            Ok(Command::Eval {
                expr: "(+ 1 2)".to_string(),
                dump: false,
            })
        );
    }

    #[test]
    fn dump_bytecode_flag() {
        assert_eq!(
            parse_args(&args(&["--dump-bytecode", "-e", "1"])),
            Ok(Command::Eval {
                expr: "1".to_string(),
                dump: true,
            })
        );
    }

    #[test]
    fn eval_requires_argument() {
        assert!(parse_args(&args(&["-e"])).is_err());
    }

    #[test]
    fn eval_rejects_repetition() {
        assert!(parse_args(&args(&["-e", "1", "-e", "2"])).is_err());
    }

    #[test]
    fn script_positional() {
        assert_eq!(
            parse_args(&args(&["prog.l"])),
            Ok(Command::Script {
                path: PathBuf::from("prog.l"),
                dump: false,
            })
        );
    }

    #[test]
    fn double_dash_treats_rest_as_script() {
        assert_eq!(
            parse_args(&args(&["--", "-weird.l"])),
            Ok(Command::Script {
                path: PathBuf::from("-weird.l"),
                dump: false,
            })
        );
    }

    #[test]
    fn rejects_unknown_option() {
        assert!(parse_args(&args(&["--bogus"])).is_err());
    }

    #[test]
    fn rejects_eval_with_script() {
        assert!(parse_args(&args(&["-e", "1", "prog.l"])).is_err());
    }

    #[test]
    fn rejects_two_scripts() {
        assert!(parse_args(&args(&["a.l", "b.l"])).is_err());
    }
}

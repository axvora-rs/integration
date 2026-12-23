//! Process exit codes matching the former Python checkers (0 / 1 / 2).

use std::process::ExitCode;

#[derive(Debug)]
pub enum ToolResult {
    Ok(String),
    Fail(String),
    Usage(String),
}

impl ToolResult {
    pub fn into_exit(self) -> ExitCode {
        match self {
            Self::Ok(message) => {
                if !message.is_empty() {
                    println!("{message}");
                }
                ExitCode::from(0)
            }
            Self::Fail(message) => {
                if !message.is_empty() {
                    if message.contains('\n') {
                        eprint!("{message}");
                        if !message.ends_with('\n') {
                            eprintln!();
                        }
                    } else {
                        eprintln!("{message}");
                    }
                }
                ExitCode::from(1)
            }
            Self::Usage(message) => {
                eprintln!("error: {message}");
                ExitCode::from(2)
            }
        }
    }
}

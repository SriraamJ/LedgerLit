use std::{env, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(directory) = args.next().filter(|_| args.next().is_none()) else {
        return ExitCode::FAILURE;
    };
    match ledgerlit::storage::backup::create_update_backup(&PathBuf::from(directory)) {
        Ok(Some(path)) => println!("{}", path.display()),
        Ok(None) => {}
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

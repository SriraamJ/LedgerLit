use std::{env, fs, io::Read};

use ledgerlit::storage::{backup::MAX_BACKUP_BYTES, online_migration::rehearse_backup};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args_os()
        .nth(1)
        .ok_or("Pass the path to a LedgerLit backup copy.")?;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BACKUP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let review = rehearse_backup(&bytes)?;
    println!("{}", serde_json::to_string_pretty(&review)?);
    Ok(())
}

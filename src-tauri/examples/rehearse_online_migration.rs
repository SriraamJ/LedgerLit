use std::{env, fs, io::Read, path::PathBuf};

use ledgerlit::storage::{
    backup::MAX_BACKUP_BYTES,
    online_migration::{rehearse_backup, stage_backup},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = env::args_os().skip(1);
    let path = arguments
        .next()
        .ok_or("Pass the path to a LedgerLit backup copy.")?;
    let target = arguments.next().map(PathBuf::from);
    if arguments.next().is_some() {
        return Err("Supply a backup and an optional new workspace database path.".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BACKUP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let review = match target {
        Some(target) => stage_backup(&bytes, &target)?,
        None => rehearse_backup(&bytes)?,
    };
    println!("{}", serde_json::to_string_pretty(&review)?);
    Ok(())
}

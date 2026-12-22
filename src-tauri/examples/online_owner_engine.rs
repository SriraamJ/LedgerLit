use std::{
    env,
    io::{self, BufRead, Write},
    path::PathBuf,
};

use ledgerlit::storage::{
    online_owner::{OnlineOwnerBooks, OwnerRequest},
    Error,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Message {
    id: u64,
    request: OwnerRequest,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("Supply the staged workspace database.")?;
    let mut books = OnlineOwnerBooks::open(&path)?;
    let mut output = io::stdout().lock();
    writeln!(output, "{{\"ready\":true}}")?;
    output.flush()?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let envelope = serde_json::from_str::<serde_json::Value>(&line)?;
        let id = envelope["id"].as_u64().ok_or("Invalid request envelope.")?;
        let response = match serde_json::from_value::<Message>(envelope) {
            Ok(message) => match books.handle(message.request) {
                Ok(result) => json!({"id": message.id, "result": result}),
                Err(Error::InvalidCredential | Error::SignedOut | Error::OwnerRequired) => {
                    json!({"id": id, "status": 401, "error": "Owner sign-in is required."})
                }
                Err(Error::SignInCooldown) => {
                    json!({"id": id, "status": 429, "error": "Try signing in again in 30 seconds."})
                }
                Err(Error::Database(_)) => {
                    json!({"id": id, "status": 500, "error": "The company database could not complete the request."})
                }
                Err(error) => json!({"id": id, "status": 409, "error": error.to_string()}),
            },
            Err(_) => json!({"id": id, "status": 400, "error": "The request could not be read."}),
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}

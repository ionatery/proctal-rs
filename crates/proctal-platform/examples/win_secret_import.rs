//! One-off import helper: reads ONE line from stdin and stores it as the secret for the
//! account given as argv[1], using the app's own secret store. Never prints the value.

use std::io::BufRead;

fn main() {
    let Some(account) = std::env::args().nth(1) else {
        eprintln!("usage: win_secret_import <account>   (secret on stdin)");
        std::process::exit(2);
    };
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() || line.trim().is_empty() {
        eprintln!("no secret on stdin");
        std::process::exit(2);
    }
    let p = proctal_platform::platform();
    match p.secrets.set(&account, Some(line.trim())) {
        Ok(()) => println!("stored {account} ({} chars)", line.trim().chars().count()),
        Err(e) => {
            eprintln!("failed: {e}");
            std::process::exit(1);
        }
    }
}

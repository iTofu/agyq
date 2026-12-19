mod capture;
mod display;
mod login;
mod setup;
mod store;

use std::env;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

use anyhow::{bail, ensure, Result};
use store::{now, valid_email, Account, Store};

const HELP: &str = "\
agyq [list]                Show accounts, AGY sign-in and quota usage
agyq [list] --offline      Use local data only, skip the AGY sign-in check
agyq [list] --remaining    Show remaining quota
agyq add                   Add the account signed in to AGY
agyq add EMAIL             Add an email offline
agyq rm NUMBER|EMAIL       Remove an account and its local quota
agyq purge                 Remove all accounts and quota snapshots
agyq setup [--dry-run]     Connect AGY's status line to agyq
agyq setup --remove        Restore the previous status line (also accepts --dry-run)
agyq capture               Read an AGY status line event from standard input
agyq --version             Print the installed version

Aliases: ls = list, remove = rm, rm --all = purge";

fn main() -> ExitCode {
    let mut args = env::args_os();
    let invoked = args
        .next()
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let args: Vec<_> = args.collect();
    let args: Vec<_> = args.iter().map(|a| a.to_str().unwrap_or("")).collect();
    // The existing statusline script calls the agyq-capture symlink without arguments.
    let passthrough = args == ["capture", "--passthrough"];
    if invoked.ends_with("agyq-capture")
        || matches!(args.as_slice(), ["capture" | "_capture"])
        || passthrough
    {
        // A bad event or unavailable cache must never interrupt status line rendering.
        let _ = capture::run(passthrough);
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str]) -> Result<ExitCode> {
    if matches!(args, ["--version" | "-V"]) {
        println!("agyq {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    let store = Store::new()?;
    match args {
        ["setup", flags @ ..] => setup::run(&store, flags)?,
        ["add"] => add(&store, None)?,
        ["add", email] => add(&store, Some(email.trim()))?,
        ["purge"] | ["rm" | "remove", "--all"] => purge(&store)?,
        ["rm" | "remove", id] => remove(&store, id)?,
        ["open"] => return Err(Command::new(store.agy()).arg0("agy").exec().into()),
        ["help" | "--help" | "-h"] => println!("{HELP}"),
        _ => {
            let options = match args {
                ["list" | "ls", flags @ ..] => flags,
                _ => args,
            };
            if options
                .iter()
                .any(|v| !matches!(*v, "--offline" | "--remaining"))
            {
                println!("{HELP}");
                return Ok(ExitCode::from(2));
            }
            let output = display::list(
                &store,
                options.contains(&"--offline"),
                options.contains(&"--remaining"),
            )?;
            if let Err(e) = io::stdout().lock().write_all(output.as_bytes()) {
                if e.kind() != io::ErrorKind::BrokenPipe {
                    return Err(e.into());
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn add(store: &Store, email: Option<&str>) -> Result<()> {
    let version = if email.is_none() {
        store.login_version()
    } else {
        None
    };
    let signed_in;
    let email = match email {
        Some(email) => email,
        None => {
            signed_in = store.signed_in_email(12).ok_or_else(|| {
                anyhow::anyhow!("Could not check AGY sign-in. Sign in or run agyq add EMAIL.")
            })?;
            &signed_in
        }
    };
    ensure!(
        valid_email(email),
        "Enter a full email address, e.g. agyq add name@example.com."
    );
    let _lock = store.lock(true)?;
    let mut records = store.accounts()?;
    if let Some(i) = records.iter().position(|a| a.matches(email)) {
        if let Some(version) = version {
            store.remember(version, Some(records[i].key()));
        }
        println!("Already added as account {}  {}", i + 1, records[i].email);
        return Ok(());
    }
    // The account registry and OS cache can be restored independently.
    // A new registration must start at the next event for this address.
    store::unlink(&store.snapshot_path(email))?;
    records.push(Account {
        email: email.to_owned(),
        added_at: now(),
    });
    store.save(&records)?;
    if let Some(version) = version {
        store.remember(version, Some(store::key(email)));
    }
    println!("Added account {}  {email}", records.len());
    Ok(())
}

fn confirm(prompt: &str) -> Result<bool> {
    print!("{prompt} [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    let confirmed = matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    if !confirmed {
        println!("Cancelled.");
    }
    Ok(confirmed)
}

fn resolve(records: &[Account], id: &str) -> Result<usize> {
    let index = if id.bytes().all(|c| c.is_ascii_digit()) {
        id.parse::<usize>()
            .ok()
            .and_then(|v| v.checked_sub(1))
            .filter(|&i| i < records.len())
    } else {
        records.iter().position(|a| a.matches(id))
    };
    index.ok_or_else(|| {
        anyhow::anyhow!("Account not found. Check the number or full email with agyq list.")
    })
}

fn remove(store: &Store, id: &str) -> Result<()> {
    let before = store.accounts()?;
    let account = &before[resolve(&before, id)?];
    if !confirm(&format!(
        "Remove {} and its local quota from agyq?",
        account.email
    ))? {
        return Ok(());
    }
    // Never hold up status line updates while the user is at the prompt.
    let _lock = store.lock(true)?;
    let mut records = store.accounts()?;
    let index = resolve(&records, id)?;
    ensure!(
        &records[index] == account,
        "Account list changed. Check agyq list and try again."
    );
    store::unlink(&store.snapshot_path(&account.email))?;
    records.remove(index);
    store.save(&records)?;
    println!("Removed {}.", account.email);
    Ok(())
}

fn purge(store: &Store) -> Result<()> {
    // Compare the original bytes so a damaged registry can still be cleared.
    let before = store::read_bytes(&store.registry)?;
    if !confirm("Remove all accounts and quota snapshots from agyq?")? {
        return Ok(());
    }
    let _lock = store.lock(true)?;
    if store::read_bytes(&store.registry)? != before {
        bail!("Account list changed. Check agyq list and try again.");
    }
    store.remove_snapshots()?;
    store.save(&[])?;
    println!("All accounts removed. Run agyq add to start again.");
    Ok(())
}

//! `noquota`: print usage for each provider. Read-only; no credential is written.

use clap::Parser;
use futures::future::join_all;
use noquota::{Client, Error, Provider, Usage, Window};
use serde_json::json;
use std::process::ExitCode;
use std::time::Duration;
use time::OffsetDateTime;

#[cfg(feature = "cache")]
use noquota::CachedClient;

/// Show Claude, Codex and Antigravity usage from local credentials. Read-only.
#[derive(Parser, Debug)]
#[command(name = "noquota", version)]
struct Cli {
    /// Providers to show: claude, codex, antigravity or agy. Defaults to every enabled provider.
    providers: Vec<Provider>,
    /// Print JSON instead of a table.
    #[arg(long)]
    json: bool,
    /// Reprint every SECS seconds until interrupted.
    #[arg(long, value_name = "SECS", value_parser = clap::value_parser!(u64).range(1..))]
    watch: Option<u64>,
}

/// Exit codes: 0 all providers ok, 2 a provider failed, 3 a window is exhausted.
const EXIT_OK: u8 = 0;
const EXIT_FAILED: u8 = 2;
const EXIT_EXHAUSTED: u8 = 3;

enum Source {
    Plain(Client),
    #[cfg(feature = "cache")]
    Cached(CachedClient),
}

impl Source {
    async fn fetch(&self, provider: Provider) -> Result<Usage, Error> {
        match self {
            Self::Plain(client) => client.fetch(provider).await,
            #[cfg(feature = "cache")]
            Self::Cached(cached) => cached.fetch(provider).await,
        }
    }
}

#[cfg(feature = "cache")]
fn make_source(watch: Option<u64>) -> Source {
    match watch {
        Some(secs) => Source::Cached(CachedClient::new(
            Client::default(),
            Duration::from_secs(secs),
        )),
        None => Source::Plain(Client::default()),
    }
}

#[cfg(not(feature = "cache"))]
fn make_source(_watch: Option<u64>) -> Source {
    Source::Plain(Client::default())
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let providers: Vec<Provider> = if cli.providers.is_empty() {
        Provider::ALL
            .into_iter()
            .filter(|provider| provider.is_enabled())
            .collect()
    } else {
        cli.providers.clone()
    };
    let source = make_source(cli.watch);

    match cli.watch {
        None => {
            let results = read_all(&source, &providers).await;
            print_results(&results, cli.json);
            ExitCode::from(exit_code(&results))
        }
        Some(secs) => loop {
            let results = read_all(&source, &providers).await;
            print_results(&results, cli.json);
            println!();
            tokio::time::sleep(Duration::from_secs(secs)).await;
        },
    }
}

async fn read_all(source: &Source, providers: &[Provider]) -> Vec<Result<Usage, Error>> {
    join_all(providers.iter().map(|provider| source.fetch(*provider))).await
}

fn exit_code(results: &[Result<Usage, Error>]) -> u8 {
    if results.iter().any(Result::is_err) {
        EXIT_FAILED
    } else if results.iter().flatten().any(Usage::is_exhausted) {
        EXIT_EXHAUSTED
    } else {
        EXIT_OK
    }
}

fn print_results(results: &[Result<Usage, Error>], as_json: bool) {
    if as_json {
        let values: Vec<serde_json::Value> = results
            .iter()
            .map(|result| match result {
                Ok(usage) => json!(usage),
                Err(err) => json!({ "provider": err.provider(), "error": err }),
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".into())
        );
    } else {
        print!("{}", render_table(results, OffsetDateTime::now_utc()));
    }
}

fn header() -> Vec<String> {
    ["PROVIDER", "WINDOW", "REMAINING", "RESETS IN", "PACE"]
        .map(str::to_string)
        .to_vec()
}

fn render_table(results: &[Result<Usage, Error>], now: OffsetDateTime) -> String {
    let mut rows = vec![header()];
    for result in results {
        match result {
            Ok(usage) => rows.extend(usage_rows(usage, now)),
            Err(err) => rows.push(vec![
                err.provider().as_str().to_string(),
                "-".into(),
                "-".into(),
                "-".into(),
                err.to_string(),
            ]),
        }
    }
    align(&rows)
}

fn usage_rows(usage: &Usage, now: OffsetDateTime) -> Vec<Vec<String>> {
    let provider = match &usage.account {
        Some(account) => format!("{} ({account})", usage.provider.as_str()),
        None => usage.provider.as_str().to_string(),
    };
    if usage.windows.is_empty() {
        let note = usage.note.clone().unwrap_or_else(|| "-".into());
        return vec![vec![provider, "-".into(), "-".into(), "-".into(), note]];
    }
    usage
        .windows
        .iter()
        .map(|window| {
            vec![
                provider.clone(),
                window.label.clone(),
                window
                    .remaining
                    .map_or("-".into(), |remaining| format!("{}%", remaining.get())),
                resets_in(window, now),
                pace_text(window, now),
            ]
        })
        .collect()
}

/// Time until the window resets, such as "2h 14m" or "3d 4h".
fn resets_in(window: &Window, now: OffsetDateTime) -> String {
    let Some(reset) = window.resets_at else {
        return "-".into();
    };
    let seconds = (reset - now).whole_seconds();
    if seconds <= 0 {
        return "now".into();
    }
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3600,
        seconds % 3600 / 60,
    );
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// Ahead means more remains than the even-spend line predicts.
fn pace_text(window: &Window, now: OffsetDateTime) -> String {
    match (window.remaining, window.expected_remaining_at(now)) {
        (Some(actual), Some(expected)) => {
            let diff = i16::from(actual.get()) - i16::from(expected.get());
            match diff.cmp(&0) {
                std::cmp::Ordering::Greater => format!("ahead {diff} pts"),
                std::cmp::Ordering::Less => format!("behind {} pts", -diff),
                std::cmp::Ordering::Equal => "on pace".into(),
            }
        }
        _ => "-".into(),
    }
}

fn align(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .map(|row| row.get(column).map_or(0, |cell| cell.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let line: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(column, cell)| format!("{cell:<width$}", width = widths[column]))
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    out
}

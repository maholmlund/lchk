use std::env;
use std::fs;
use std::path;

use anyhow::Context;
use anyhow::{Result, bail};
use clap::Parser;
use reqwest::blocking::{Client, Response};

/// A program to verify the language of a file
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// File to check
    #[arg(index = 1)]
    file: String,

    #[arg(long, short, default_value = "en_US")]
    language: String,
}

#[derive(Debug)]
struct Mistake {}

fn read_api_key() -> Result<String> {
    let config_file = match env::var("XDG_CONFIG_HOME") {
        Ok(config) => path::Path::new(&config).join("lchk").join("config.txt"),
        Err(_) => {
            let home = env::var("HOME").context("HOME env var not set")?;
            path::Path::new(&home)
                .join(".config")
                .join("lchk")
                .join("config.txt")
        }
    };

    let key = fs::read_to_string(&config_file)
        .with_context(|| format!("could not read config file {}", config_file.display()))?;
    Ok(key.trim().to_owned())
}

fn read_file(args: &Args) -> Result<Vec<String>> {
    if !args.file.ends_with(".txt") {
        bail!("unsupported file type")
    }
    let content = fs::read_to_string(&args.file)
        .with_context(|| format!("could not read file {}", args.file))?;
    Ok(vec![content])
}

fn make_request(args: &Args, key: &str, text: &Vec<String>) -> Result<Response> {
    let client = Client::new();
    let text = text
        .iter()
        .map(|s| format!("<p>{}</p>", s))
        .collect::<Vec<String>>()
        .join("");
    let body = serde_json::json!({
        "html": text,
        "language": args.language,
        "includeExplanations": false,
    });

    let response = client
        .post("https://scribens-grammar-checker-writing-api.p.rapidapi.com/check")
        .header("x-rapidapi-key", key)
        .header(
            "x-rapidapi-host",
            "scribens-grammar-checker-writing-api.p.rapidapi.com",
        )
        .json(&body)
        .send()
        .context("failed making request to Scribens API")?;
    Ok(response)
}

fn make_token_usage(used: i32, limit: i32) -> String {
    static PROGRESS_BAR_WIDTH: i32 = 40;
    let filled = (PROGRESS_BAR_WIDTH * used / limit).clamp(0, PROGRESS_BAR_WIDTH);
    let bar = format!(
        "[{}{}]",
        "━".repeat(filled as usize),
        "┄".repeat((PROGRESS_BAR_WIDTH - filled) as usize)
    );
    format!("Tokens used: {}/{} {}", used, limit, bar)
}

fn parse_mistakes(data: String) -> Vec<Mistake> {
    println!("{}", data);
    vec![]
}

fn main() -> Result<()> {
    let args = Args::parse();
    let key = read_api_key()?;

    let data = read_file(&args)?;
    let result = make_request(&args, &key, &data)?;
    let tokens_max = result.headers()["x-ratelimit-ai-credits-limit"]
        .to_str()?
        .parse::<i32>()?;
    let tokens_used = tokens_max
        - result.headers()["x-ratelimit-ai-credits-remaining"]
            .to_str()?
            .parse::<i32>()?;
    println!("{}", make_token_usage(tokens_used, tokens_max));
    let _mistakes = parse_mistakes(result.text()?);
    Ok(())
}

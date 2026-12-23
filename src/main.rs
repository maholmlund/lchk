use std::env;
use std::fs;
use std::path;

use anyhow::Context;
use anyhow::{Result, bail};
use clap::Parser;
use reqwest::blocking::{Client, Response};
use serde_json::Value;

/// A program to verify the language of a file
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// File to check
    #[arg(index = 1)]
    file: String,

    #[arg(long, short, default_value = "en-US")]
    language: String,
}

#[derive(Debug)]
struct Mistake {
    start: usize,
    end: usize,
    suggestions: Vec<String>,
}

#[derive(Debug)]
struct GrammarResponse {
    token_limit: u32,
    tokens_used: u32,
    mistakes: Vec<Mistake>,
}

impl GrammarResponse {
    pub fn new(response: Response) -> Result<Self> {
        let token_limit = response.headers()["x-ratelimit-ai-credits-limit"]
            .to_str()?
            .parse::<u32>()?;
        let tokens_used = token_limit
            - response.headers()["x-ratelimit-ai-credits-remaining"]
                .to_str()?
                .parse::<u32>()?;

        let response_data: Value = serde_json::from_str(&response.text()?)?;
        let mut mistakes = Vec::new();

        for mistake in response_data["mistakes"]
            .as_array()
            .context("failed parsing mistake array in response")?
        {
            mistakes.push(Mistake {
                start: mistake["startOffset"]
                    .to_string()
                    .parse::<usize>()
                    .context("failed parsing startOffset in response")?,
                end: mistake["endOffset"]
                    .to_string()
                    .parse::<usize>()
                    .context("failed parsing endOffset in response")?,
                suggestions: mistake["suggestions"]
                    .as_array()
                    .context("failed parsing suggestion array in response")?
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .context("failed parsing suggestion to string in response")
                            .unwrap()
                            .to_string()
                    })
                    .collect(),
            });
        }

        Ok(Self {
            token_limit,
            tokens_used,
            mistakes,
        })
    }
}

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

fn parse_file(filename: &str) -> Result<String> {
    if !(filename.ends_with(".txt") || filename.ends_with(".md")) {
        bail!("unsupported file type")
    }
    let content = fs::read_to_string(filename)
        .with_context(|| format!("could not read file {}", filename))?;
    Ok(content)
}

fn make_request(args: &Args, key: &str, text: &str) -> Result<Response> {
    let client = Client::new();
    let html = format!("<p>{}</p>", html_escape::encode_text(text));
    let body = serde_json::json!({
        "html": html,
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
    if response.status() != 200 {
        bail!(
            "received status {} from Scribens API: {}",
            response.status(),
            response.text()?
        );
    }
    Ok(response)
}

fn make_token_usage(used: u32, limit: u32) -> String {
    static PROGRESS_BAR_WIDTH: u32 = 40;
    let filled = (PROGRESS_BAR_WIDTH * used / limit).clamp(0, PROGRESS_BAR_WIDTH);
    let bar = format!(
        "[{}{}]",
        "━".repeat(filled as usize),
        "┄".repeat((PROGRESS_BAR_WIDTH - filled) as usize)
    );
    format!("Tokens used: {}/{} {}", used, limit, bar)
}

fn print_mistakes(mistakes: &Vec<Mistake>, original: &str) {
    if mistakes.is_empty() {
        println!("No mistakes found");
        return;
    }
    // The indexes are based on UTF-16 code points so extra work is needed
    let original = original.encode_utf16().collect::<Vec<u16>>();

    for mistake in mistakes {
        let mut context_start = 0;
        for (i, c) in original.iter().enumerate() {
            if i + 1 == mistake.start {
                break;
            }
            if *c == ' ' as u16 {
                context_start = i;
            }
        }
        let context_end = match original[mistake.end..]
            .iter()
            .enumerate()
            .filter(|(_, c)| **c == 0x0020_u16 /* space in UTF16 */)
            .nth(1) // skip the space right after the mistake
            .map(|(i, _)| i)
        {
            None => mistake.end,
            Some(i) => mistake.end + i,
        };
        let context = format!(
            "{}\x1b[31m{}\x1b[0m{}",
            String::from_utf16(&original[context_start..mistake.start])
                .unwrap()
                .trim_start(),
            String::from_utf16(&original[mistake.start..mistake.end]).unwrap(),
            String::from_utf16(&original[mistake.end..context_end])
                .unwrap()
                .trim_end(),
        );

        println!("┃ {}", context.trim());
        print!("┃ Suggestions:");
        for suggestion in &mistake.suggestions {
            print!(" \x1b[32m{}\x1b[0m", suggestion);
        }
        print!("\n\n");
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let key = read_api_key()?;

    let data = parse_file(&args.file)?;
    let response = GrammarResponse::new(make_request(&args, &key, &data)?)?;
    print_mistakes(&response.mistakes, &data);
    println!(
        "\nTotal words: {}",
        data.split_whitespace().collect::<Vec<&str>>().len()
    );
    println!(
        "{}",
        make_token_usage(response.tokens_used, response.token_limit)
    );
    Ok(())
}

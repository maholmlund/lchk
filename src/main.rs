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
struct Paragraph {
    line: usize,
    column: usize,
    text: String,
}

#[derive(Debug)]
struct FileData {
    word_count: usize,
    paragraphs: Vec<Paragraph>,
}

impl FileData {
    pub fn new(paragaphs: Vec<Paragraph>) -> Self {
        let mut word_count = 0;
        for p in &paragaphs {
            word_count += p.text.split_whitespace().count();
        }
        Self {
            word_count: word_count,
            paragraphs: paragaphs,
        }
    }

    pub fn to_html(&self) -> String {
        self.paragraphs
            .iter()
            .map(|p| format!("<p>{}</p>", p.text))
            .collect::<Vec<String>>()
            .join("")
    }
}

#[derive(Debug)]
struct Mistake {
    paragraph: usize,
    start: usize,
    end: usize,
    suggestions: Vec<String>,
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

fn parse_file(filename: &str) -> Result<FileData> {
    if !(filename.ends_with(".txt") || filename.ends_with(".md")) {
        bail!("unsupported file type")
    }
    let content = fs::read_to_string(filename)
        .with_context(|| format!("could not read file {}", filename))?;
    let mut line_index = 0;
    let mut paragaphs = Vec::new();
    for line in content.split("\n") {
        if line.len() == 0 {
            line_index += 1;
            continue;
        }
        paragaphs.push(Paragraph {
            line: line_index,
            column: 0,
            text: line.to_string(),
        });
        line_index += 1;
    }
    Ok(FileData::new(paragaphs))
}

fn make_request(args: &Args, key: &str, text: String) -> Result<Response> {
    let client = Client::new();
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

fn parse_mistakes(data: String) -> Result<Vec<Mistake>> {
    let data: Value = serde_json::from_str(&data).context("failed parsing returned JSON")?;
    let mut mistakes = Vec::new();

    for mistake in data["mistakes"].as_array().unwrap() {
        mistakes.push(Mistake {
            paragraph: mistake["paragraphIndex"]
                .to_string()
                .parse::<usize>()
                .unwrap(),
            start: mistake["startOffset"].to_string().parse::<usize>().unwrap(),
            end: mistake["endOffset"].to_string().parse::<usize>().unwrap(),
            suggestions: mistake["suggestions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect(),
        });
    }
    Ok(mistakes)
}

fn print_mistakes(mistakes: &Vec<Mistake>, original: &FileData) {
    if mistakes.len() == 0 {
        println!("No mistakes found");
        return;
    }

    for mistake in mistakes {
        let paragraph = &original.paragraphs[mistake.paragraph];
        let line = paragraph.line;
        let column = paragraph.column + mistake.start;

        let mut context = Vec::new();
        for (i, c) in paragraph.text.chars().enumerate() {
            if i == column {
                context.append(&mut vec!['\x1b', '[', '3', '1', 'm']);
            }
            if i < column - 1 {
                if c == ' ' {
                    context = Vec::new();
                } else {
                    context.push(c);
                }
            } else if i > mistake.end + 1 {
                if c == ' ' {
                    break;
                } else {
                    context.push(c);
                }
            } else {
                context.push(c);
            }
            if i == mistake.end - 1 {
                context.append(&mut vec!['\x1b', '[', '0', 'm']);
            }
        }

        println!(
            "In {}:{}: {}",
            line + 1,
            column + 1,
            context.iter().collect::<String>()
        );
        print!("Suggestions:");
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
    let result = make_request(&args, &key, data.to_html())?;
    let tokens_max = result.headers()["x-ratelimit-ai-credits-limit"]
        .to_str()?
        .parse::<i32>()?;
    let tokens_used = tokens_max
        - result.headers()["x-ratelimit-ai-credits-remaining"]
            .to_str()?
            .parse::<i32>()?;
    let mistakes = parse_mistakes(result.text()?)?;
    print_mistakes(&mistakes, &data);
    println!("\nTotal words: {}", data.word_count);
    println!("{}", make_token_usage(tokens_used, tokens_max));
    Ok(())
}

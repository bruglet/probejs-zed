mod cli;
mod game;
mod lsp;
mod mcp;
mod snippets;
use anyhow::{Context, Result};
use game::Game;
use serde_json::{Value as V, json};
use std::{
    env,
    io::{self, Write},
    path::PathBuf,
};

fn send(lsp: bool, v: V) {
    let s = v.to_string();
    let mut out = io::stdout().lock();
    let result = if lsp {
        write!(out, "Content-Length: {}\r\n\r\n{s}", s.len())
    } else {
        writeln!(out, "{s}")
    };
    if result.and_then(|_| out.flush()).is_err() {
        std::process::exit(0)
    }
}
fn reply(lsp: bool, id: V, v: V) {
    send(lsp, json!({"jsonrpc":"2.0","id":id,"result":v}))
}
fn error(lsp: bool, id: V, code: i32, msg: &str) {
    send(
        lsp,
        json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}}),
    )
}
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let root = match args.next() {
        Some(s) => PathBuf::from(s),
        None => env::current_dir()?,
    }
    .canonicalize()?;
    let game = Game::new(root);
    match mode.as_str() {
        "mcp" => mcp::serve(game, args.collect()),
        "lsp" => lsp::serve(game),
        "cli" => cli::run(
            game,
            &args.next().context("Missing task name")?,
            args.next(),
        ),
        _ => anyhow::bail!(
            "Usage: probejs-zed mcp ROOT [--reload] [--commands] | lsp ROOT | cli ROOT TASK [FILE]"
        ),
    }
}

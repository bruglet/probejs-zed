use super::*;
use crate::game::{side, walk};
use anyhow::{bail, ensure};
use regex::RegexBuilder;
use std::{
    fs::{self, File},
    io::{BufRead, Read, Seek, SeekFrom},
    process::Command,
};

fn tools(flags: &[String]) -> Vec<V> {
    let mut tools = vec![];
    let mut add = |name: &str, desc: &str, fields: &str, required: &[&str]| {
        let mut props = json!({});
        for key in fields.split_whitespace() {
            props[key] = match key {
                "limit" => json!({"type":"integer","minimum":1,"maximum":100}),
                "offset" => json!({"type":"integer","minimum":0}),
                "refresh" => json!({"type":"boolean"}),
                "side" => json!({"type":"string","enum":["server","client","startup"]}),
                "pattern" => {
                    json!({"type":"string","description":"Rust regex, e.g. ^create:.*gear"})
                }
                _ => json!({"type":"string"}),
            };
        }
        tools.push(json!({"name":name,"description":desc,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}}))
    };
    for (name, desc, fields, required) in [
        ("list_registries", "List live registries.", "", &[][..]),
        (
            "query_registry_objects",
            "Find IDs in a registry, e.g. minecraft:item.",
            "registry",
            &["registry"],
        ),
        (
            "query_tags",
            "Find tags in a registry.",
            "registry",
            &["registry"],
        ),
        (
            "query_tagged_objects",
            "List members of tag id in registry.",
            "registry id",
            &["registry", "id"],
        ),
        (
            "get_object_tags",
            "List tags for object id in registry.",
            "registry id",
            &["registry", "id"],
        ),
        ("list_commands", "Search live command usage.", "", &[]),
        (
            "list_recipes",
            "Find recipes. Check source for local-only fallback.",
            "",
            &[],
        ),
    ] {
        add(
            name,
            desc,
            &format!("{fields} pattern limit offset refresh"),
            required,
        )
    }
    add(
        "get_recipe_json",
        "Read a recipe by namespaced ID.",
        "id",
        &["id"],
    );
    add(
        "search_types",
        "Search side declarations or a Java package (e.g. net.minecraft.world.item) for literal text. Up to 40 matches.",
        "side package text",
        &["side", "text"],
    );
    add(
        "check_types",
        "Check saved scripts against the generated jsconfig with tsgo or tsc.",
        "side",
        &["side"],
    );
    add(
        "runtime_diagnostics",
        "Read current KubeJS console errors or warnings, 20 per page. Default kind is errors.",
        "side kind offset",
        &["side"],
    );
    add(
        "recent_log",
        "Read the last 8 KiB of a KubeJS log. May include earlier runs.",
        "side",
        &["side"],
    );
    if flags.iter().any(|f| f == "--reload") {
        add(
            "reload_scripts",
            "Reload saved scripts in Minecraft. Verify separately with recent_log.",
            "side",
            &["side"],
        )
    }
    if flags.iter().any(|f| f == "--commands") {
        add(
            "run_command",
            "Execute one in-game command as a player. Can change the world.",
            "command",
            &["command"],
        )
    }
    tools
}
fn search(g: &Game, s: &str, pkg: &str, text: &str) -> Result<V> {
    ensure!(!text.is_empty(), "Provide search text");
    let base = g.root.join(".probe");
    let dir = if pkg.is_empty() {
        base.join("@side-only").join(s)
    } else {
        ensure!(
            pkg.split('.').all(|p| !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_$".contains(&b))),
            "Invalid package"
        );
        base.join("@package").join(pkg.replace('.', "/"))
    };
    ensure!(
        dir.canonicalize()
            .context("Run a ProbeJS dump or check the package name")?
            .starts_with(&g.root),
        "Invalid dump path"
    );
    let mut hits = vec![];
    let complete = walk(&dir, &mut |p| {
        if !p.to_string_lossy().ends_with(".d.ts") {
            return true;
        }
        if let Ok(data) = fs::read_to_string(p) {
            for (i, line) in data.lines().enumerate() {
                if let Some(at) = line.find(text) {
                    let start = line.floor_char_boundary(at.saturating_sub(120));
                    hits.push(json!({"file":p.strip_prefix(&g.root).unwrap(),"line":i+1,"text":line[start..].chars().take(400).collect::<String>()}));
                    if hits.len() >= 40 {
                        return false;
                    }
                }
            }
        }
        true
    })?;
    Ok(json!({"matches":hits,"truncated":!complete}))
}
fn call(g: &mut Game, name: &str, a: &V) -> Result<V> {
    let arg = |k: &str| a[k].as_str().context("Missing string argument");
    if a["refresh"] == true {
        g.clear()
    }
    match name {
        "search_types" => {
            return search(
                g,
                side(arg("side")?)?,
                arg("package").unwrap_or(""),
                arg("text")?,
            );
        }
        "runtime_diagnostics" => {
            return g.console(
                arg("side")?,
                arg("kind").unwrap_or("errors"),
                a["offset"].as_u64().unwrap_or(0) as usize,
            );
        }
        "recent_log" => {
            let mut f = File::open(
                g.root
                    .join(format!("logs/kubejs/{}.log", side(arg("side")?)?)),
            )?;
            f.seek(SeekFrom::Start(f.metadata()?.len().saturating_sub(8192)))?;
            let mut buf = vec![];
            f.take(8192).read_to_end(&mut buf)?;
            return Ok(json!({"tail":String::from_utf8_lossy(&buf)}));
        }
        "check_types" => {
            let path = g.root.join(format!(
                "kubejs/{}_scripts/jsconfig.json",
                side(arg("side")?)?
            ));
            ensure!(
                path.is_file(),
                "Missing jsconfig.json. Generate a ProbeJS dump first"
            );
            let configured = env::var("PROBEJS_TSGO").ok().or_else(|| {
                let path = env::current_exe()
                    .ok()?
                    .parent()?
                    .join("typescript/lib")
                    .join(format!("tsgo{}", env::consts::EXE_SUFFIX));
                path.is_file().then(|| path.to_string_lossy().into_owned())
            });
            for compiler in [configured.as_deref().unwrap_or("tsgo"), "tsc"] {
                let output = Command::new(compiler)
                    .args([
                        "--noEmit",
                        "--pretty",
                        "false",
                        "--allowJs",
                        "--checkJs",
                        "-p",
                    ])
                    .arg(path.strip_prefix(&g.root)?)
                    .current_dir(&g.root)
                    .output();
                match output {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    other => {
                        let o = other?;
                        let bytes = [o.stdout, o.stderr].concat();
                        return Ok(
                            json!({"compiler":compiler,"ok":o.status.success(),"diagnostics":String::from_utf8_lossy(&bytes[..bytes.len().min(12000)]),"truncated":bytes.len()>12000}),
                        );
                    }
                }
            }
            bail!("Install tsgo or tsc on the helper PATH")
        }
        "reload_scripts" => return g.post(&format!("reload/{}", side(arg("side")?)?), V::Null),
        "run_command" => return g.post("probejs/run-command", json!({"command":arg("command")?})),
        "get_recipe_json" => return g.recipe(arg("id")?),
        _ => {}
    }
    let mut source = "live".to_owned();
    let raw = if name == "list_recipes" {
        let (src, ids) = g.recipes()?;
        source = src;
        std::sync::Arc::new(json!(ids))
    } else {
        g.query(
            name,
            arg("registry").unwrap_or("item"),
            arg("id").unwrap_or(""),
        )?
    };
    let rows = raw
        .as_array()
        .or_else(|| raw["commands"].as_array())
        .context("Unexpected response shape")?;
    let pattern = arg("pattern").unwrap_or("");
    ensure!(pattern.len() <= 512, "Pattern too long");
    let regex = RegexBuilder::new(pattern).size_limit(1 << 20).build()?;
    let skip = a["offset"].as_u64().unwrap_or(0);
    let limit = a["limit"].as_u64().unwrap_or(40).clamp(1, 100);
    let mut items = vec![];
    let mut total = 0;
    for row in rows.iter().filter_map(V::as_str) {
        if pattern.is_empty() || regex.is_match(row) {
            if total >= skip && items.len() < limit as usize {
                items.push(row)
            }
            total += 1;
        }
    }
    Ok(
        json!({"source":source,"total":total,"offset":skip,"items":items,"playerName":raw["playerName"]}),
    )
}
pub fn serve(mut game: Game, flags: Vec<String>) -> Result<()> {
    let tools = tools(&flags);
    for line in io::stdin().lock().lines() {
        let Ok(req) = serde_json::from_str::<V>(&line?) else {
            error(false, V::Null, -32700, "Invalid JSON");
            continue;
        };
        let Some(id) = req.get("id").cloned() else {
            continue;
        };
        let p = &req["params"];
        let result = match req["method"].as_str().unwrap_or("") {
            "initialize" => {
                let ver = match p["protocolVersion"].as_str() {
                    Some(v @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")) => v,
                    _ => "2025-11-25",
                };
                json!({"protocolVersion":ver,"capabilities":{"tools":{}},"serverInfo":{"name":"probejs-zed","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools":tools}),
            "tools/call" => {
                let name = p["name"].as_str().unwrap_or("");
                if !tools.iter().any(|t| t["name"] == name) {
                    error(false, id, -32602, "Unknown or disabled tool");
                    continue;
                }
                let (bad, text) = match call(&mut game, name, &p["arguments"]) {
                    Ok(v) => (false, v.to_string()),
                    Err(e) => (true, format!("{e:#}")),
                };
                let (bad, text) = if text.len() > 64000 {
                    (true, "Response too large. Narrow the request.".into())
                } else {
                    (bad, text)
                };
                json!({"isError":bad,"content":[{"type":"text","text":text}]})
            }
            _ => {
                error(false, id, -32601, "Unknown method");
                continue;
            }
        };
        reply(false, id, result)
    }
    Ok(())
}

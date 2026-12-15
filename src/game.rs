use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub fn side(s: &str) -> Result<&str> {
    ensure!(
        matches!(s, "server" | "client" | "startup"),
        "Expected server, client or startup"
    );
    Ok(s)
}
pub fn id(s: &str) -> Result<String> {
    let s = s.strip_prefix('#').unwrap_or(s);
    let (ns, path) = s.split_once(':').unwrap_or(("minecraft", s));
    let valid = |p: &str| {
        !matches!(p, "" | "." | "..")
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
    };
    ensure!(
        valid(ns) && path.split('/').all(valid),
        "Invalid resource ID"
    );
    Ok(format!("{ns}/{}", path.replace('/', "%2F")))
}
pub fn walk(dir: &Path, visit: &mut impl FnMut(&Path) -> bool) -> Result<bool> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let ty = e.file_type()?;
        if (ty.is_dir() && !walk(&e.path(), visit)?) || (ty.is_file() && !visit(&e.path())) {
            return Ok(false);
        }
    }
    Ok(true)
}
pub struct Game {
    pub root: PathBuf,
    http: ureq::Agent,
    cache: HashMap<String, (Instant, Arc<V>, usize)>,
}
impl Game {
    pub fn new(root: PathBuf) -> Self {
        let http = ureq::Agent::config_builder()
            .max_redirects(0)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .into();
        Self {
            root,
            http,
            cache: HashMap::new(),
        }
    }
    pub fn config(&self) -> Result<(u16, String)> {
        let c: V = serde_json::from_slice(
            &fs::read(self.root.join("kubejs/config/web_server.json"))
                .context("Open the Minecraft root and enable the KubeJS web server")?,
        )?;
        ensure!(c["enabled"] != false, "KubeJS web server disabled");
        let port = u16::try_from(c["port"].as_u64().unwrap_or(61423))?;
        Ok((port, c["auth"].as_str().unwrap_or_default().into()))
    }
    pub fn clear(&mut self) {
        self.cache.clear()
    }
    pub fn get(&mut self, path: &str) -> Result<Arc<V>> {
        if let Some((time, v, _)) = self.cache.get(path)
            && time.elapsed() < Duration::from_secs(20)
        {
            return Ok(v.clone());
        }
        let (port, _) = self.config()?;
        let mut r = self
            .http
            .get(format!("http://127.0.0.1:{port}/api/{path}"))
            .call()
            .with_context(|| {
                format!("GET {path} failed. Check Minecraft and endpoint availability")
            })?;
        ensure!(r.status().is_success(), "Unexpected status {}", r.status());
        let data = r.body_mut().with_config().limit(32 << 20).read_to_vec()?;
        let v: Arc<V> = Arc::new(serde_json::from_slice(&data)?);
        // Bound retained responses both by count and by estimated heap size.
        let bytes = data.len() + v.as_array().map_or(0, |a| a.capacity() * size_of::<V>());
        if self.cache.len() >= 256
            || self.cache.values().map(|e| e.2).sum::<usize>() + bytes > 24 << 20
        {
            self.clear()
        }
        if bytes <= 24 << 20 {
            self.cache
                .insert(path.into(), (Instant::now(), v.clone(), bytes));
        }
        Ok(v)
    }
    pub fn console(&self, s: &str, kind: &str, offset: usize) -> Result<V> {
        side(s)?;
        ensure!(
            matches!(kind, "errors" | "warnings"),
            "Use errors or warnings"
        );
        let (port, auth) = self.config()?;
        ensure!(!auth.is_empty(), "Missing KubeJS auth");
        let mut resp = self
            .http
            .get(format!("http://127.0.0.1:{port}/api/console/{s}/{kind}"))
            .header("Authorization", format!("Bearer {auth}"))
            .call()?;
        ensure!(
            resp.status().is_success(),
            "Unexpected status {}",
            resp.status()
        );
        let v: V = serde_json::from_slice(
            &resp
                .body_mut()
                .with_config()
                .limit(16 << 20)
                .read_to_vec()?,
        )?;
        let all = v.as_array().context("Expected console lines")?;
        let items:Vec<_>=all.iter().skip(offset).take(20).map(|row|json!({
          "message":row["message"].as_str().unwrap_or("").chars().take(800).collect::<String>(),
          "timestamp":row["timestamp"],
          "locations":row["script_source_lines"].as_array().map(|a|&a[..a.len().min(3)])
        })).collect();
        Ok(json!({"total":all.len(),"offset":offset,"items":items}))
    }
    pub fn post(&mut self, path: &str, body: V) -> Result<V> {
        let (port, auth) = self.config()?;
        ensure!(!auth.is_empty(), "KubeJS auth missing");
        self.clear();
        let mut resp = self
            .http
            .post(format!("http://127.0.0.1:{port}/api/{path}"))
            .header("Authorization", format!("Bearer {auth}"))
            .header("Content-Type", "application/json")
            .send(if body.is_null() {
                String::new()
            } else {
                body.to_string()
            })?;
        ensure!(
            resp.status().is_success(),
            "Unexpected status {}",
            resp.status()
        );
        let s = resp
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()?;
        Ok(serde_json::from_str(&s).unwrap_or(json!({"accepted":true,"response":s})))
    }
    pub fn query(&mut self, kind: &str, registry: &str, value: &str) -> Result<Arc<V>> {
        let r = id(registry)?;
        let path = match kind {
            "list_registries" => "registries".into(),
            "query_registry_objects" => format!("registries/{r}/keys"),
            "query_tags" => format!("tags/{r}"),
            "query_tagged_objects" => format!("tags/{r}/values/{}", id(value)?),
            "get_object_tags" => format!("tags/{r}/keys/{}", id(value)?),
            "list_commands" => "probejs/list-commands".into(),
            _ => bail!("Unknown query"),
        };
        self.get(&path)
    }
    pub fn recipes(&mut self) -> Result<(String, Vec<String>)> {
        if let Ok(v) = self.get("probejs/recipe-ids")
            && let Some(m) = v.as_object()
        {
            return Ok((
                "live".into(),
                m.values()
                    .filter_map(V::as_array)
                    .flatten()
                    .filter_map(V::as_str)
                    .map(String::from)
                    .collect(),
            ));
        }
        let dir = self.root.join("kubejs/data");
        let mut ids = vec![];
        if dir.is_dir() {
            walk(&dir, &mut |p| {
                if let Some(s) = p
                    .strip_prefix(&dir)
                    .ok()
                    .and_then(Path::to_str)
                    .and_then(|s| s.strip_suffix(".json"))
                    && let normalized = s.replace(std::path::MAIN_SEPARATOR, "/")
                    && let Some((ns, name)) = normalized.split_once("/recipe/")
                    && !ns.contains('/')
                {
                    ids.push(format!("{ns}:{name}"))
                }
                true
            })?;
        }
        Ok(("local kubejs/data only".into(), ids))
    }
    pub fn recipe(&mut self, key: &str) -> Result<V> {
        let safe = id(key)?;
        if let Ok(v) = self.get(&format!(
            "probejs/recipe-id?recipe-id={}",
            key.replace(':', "%3A").replace('/', "%2F")
        )) {
            return Ok(json!({"source":"live","recipe":v.as_ref()}));
        }
        let (ns, name) = safe.split_once('/').unwrap();
        let file = self
            .root
            .join(format!(
                "kubejs/data/{ns}/recipe/{}.json",
                name.replace("%2F", "/")
            ))
            .canonicalize()
            .context("No live recipe endpoint or matching local recipe")?;
        ensure!(
            file.starts_with(&self.root) && file.metadata()?.len() < 1 << 20,
            "Invalid recipe file"
        );
        Ok(json!({"source":"local","recipe":serde_json::from_slice::<V>(&fs::read(file)?)?}))
    }
}

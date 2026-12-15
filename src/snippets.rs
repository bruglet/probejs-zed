use super::*;
use std::fs;

pub fn load(root: &std::path::Path) -> Result<V> {
    let path = root.join(".vscode/probejs.code-snippets");
    let mut map = if path.exists() {
        anyhow::ensure!(path.metadata()?.len() < 4 << 20, "Snippet file too large");
        serde_json::from_slice::<V>(&fs::read(path)?)?
    } else {
        json!({})
    };
    anyhow::ensure!(map.is_object(), "Expected a snippet map");
    map["KubeJS for of"] =
        json!({"prefix":"forletof","body":["for (let ${1:item} of ${2:items}) {","\t$0","}"]});
    Ok(map)
}
pub fn index(root: &std::path::Path) -> Vec<(String, String, String)> {
    let mut items = vec![];
    if let Ok(V::Object(map)) = load(root) {
        for (name, v) in map {
            let body = match &v["body"] {
                V::String(s) => s.clone(),
                V::Array(a) => a
                    .iter()
                    .filter_map(V::as_str)
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => continue,
            };
            let prefixes = v["prefix"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(&v["prefix"]));
            for p in prefixes.iter().filter_map(V::as_str) {
                items.push((p.into(), name.clone(), body.clone()))
            }
        }
    }
    items.sort_unstable();
    items
}
pub fn complete(items: &[(String, String, String)], s: &str) -> V {
    let word = s
        .rsplit(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '@' | '$'))
        .next()
        .unwrap_or("");
    if word.is_empty() {
        return json!([]);
    }
    let i = items.partition_point(|x| x.0.as_str() < word);
    let suggestions:Vec<_>=items[i..].iter().take_while(|x|x.0.starts_with(word)).take(30).map(|(prefix,name,body)|json!({"label":prefix,"detail":name,"kind":15,"insertTextFormat":2,"insertText":body})).collect();
    json!({"isIncomplete":true,"items":suggestions})
}

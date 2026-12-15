use zed_extension_api::{self as zed, settings::LspSettings};
struct Probe;
impl zed::Extension for Probe {
    fn new() -> Self {
        Self
    }
    fn language_server_command(
        &mut self,
        id: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let configured = LspSettings::for_worktree(&id.to_string(), tree)
            .ok()
            .and_then(|s| s.binary)
            .and_then(|b| b.path);
        let command = configured
            .or_else(|| option_env!("PROBEJS_BUNDLED").map(String::from))
            .or_else(|| tree.which("probejs-zed"))
            .ok_or("Set lsp.probejs.binary.path to the probejs-zed executable")?;
        Ok(zed::Command {
            command,
            args: vec!["lsp".into(), tree.root_path()],
            env: vec![],
        })
    }
}
zed::register_extension!(Probe);

pub const NAME: &str = "CometixCode";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Claude Code reference version this build targets (reported by `--version`).
pub const PARITY_VERSION: &str = "2.1.332";
/// Official Claude Code version reported in HTTP User-Agent.
/// Intentionally pinned (not `CARGO_PKG_VERSION`) so API-facing identity
/// stays `claude-cli/2.1.241`, independent of the Cometix crate version.
pub const USER_AGENT_VERSION: &str = "2.1.241";
pub const DESCRIPTION: &str = "Terminal-based AI coding assistant";
/// Maps to: CC `constants/product.ts#PRODUCT_URL`.
pub const PRODUCT_URL: &str = "https://code.cometix.dev";

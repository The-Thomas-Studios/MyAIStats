//! MyAIStats core: discovery, parsing, dedup, pricing, storage and aggregation.
//!
//! This crate has no Tauri dependency so it can be unit-tested in isolation.

pub const APP_NAME: &str = "MyAIStats";

#[cfg(test)]
mod tests {
    #[test]
    fn it_builds() {
        assert_eq!(super::APP_NAME, "MyAIStats");
    }
}

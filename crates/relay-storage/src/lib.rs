#[cfg(test)]
mod tests {
    #[test]
    fn workspace_smoke() {
        assert_eq!(env!("CARGO_PKG_NAME"), "relay-storage");
    }
}

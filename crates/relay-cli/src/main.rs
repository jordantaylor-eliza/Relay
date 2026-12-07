fn main() {}

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_smoke() {
        assert_eq!(env!("CARGO_BIN_NAME"), "relay");
    }
}

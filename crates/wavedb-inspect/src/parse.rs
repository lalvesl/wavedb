//! Parsing what the command line carries.

/// A block address: decimal, or `0x…` in hex.
///
/// # Errors
/// A message for clap when the text is neither.
pub fn address(text: &str) -> Result<u64, String> {
    let parsed = text.strip_prefix("0x").map_or_else(
        || text.parse::<u64>(),
        |hex| u64::from_str_radix(hex, 16),
    );
    parsed.map_err(|_| {
        format!("`{text}` is not a block address (decimal or 0x…)")
    })
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_address_parses_in_decimal_and_in_hex() {
        assert_eq!(address("6720"), Ok(6720));
        assert_eq!(address("0x1a40"), Ok(0x1a40));
    }

    #[test]
    fn a_bad_address_says_what_it_wanted() {
        let e = address("0xzz").unwrap_err();
        assert!(e.contains("not a block address"), "{e}");
        assert!(address("").is_err());
        assert!(address("-1").is_err());
    }
}

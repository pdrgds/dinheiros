/// Check if a symbol is a Tesouro Direto bond.
pub fn is_tesouro(symbol: &str) -> bool {
    symbol.starts_with("Tesouro")
}

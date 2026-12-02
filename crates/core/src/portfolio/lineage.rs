use std::collections::HashMap;

use chrono::NaiveDate;
use rusqlite::Result;

use crate::db::Database;

/// Ticker changes recorded in `symbol_lineage`: transactions on `old_symbol`
/// dated on or before the change date belong to `new_symbol`.
#[derive(Debug, Clone, Default)]
pub struct Lineage {
    edges: HashMap<String, (String, NaiveDate)>,
}

impl Lineage {
    pub fn load(db: &Database) -> Result<Self> {
        let mut stmt = db
            .conn()
            .prepare("SELECT old_symbol, new_symbol, date FROM symbol_lineage")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;

        let mut edges = HashMap::new();
        for row in rows {
            let (old, new, date) = row?;
            if let Ok(date) = NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
                edges.insert(old, (new, date));
            }
        }
        Ok(Self { edges })
    }

    /// The symbol a transaction on `symbol` dated `date` belongs to today.
    /// Makes at most one hop per lineage row, so a cycle cannot loop forever.
    pub fn canonical(&self, symbol: &str, date: NaiveDate) -> String {
        let mut current = symbol;
        for _ in 0..self.edges.len() {
            match self.edges.get(current) {
                Some((next, until)) if date <= *until => current = next,
                _ => break,
            }
        }
        current.to_string()
    }

    /// Every symbol that maps into `symbol`, directly or through a chain, sorted.
    pub fn former_symbols(&self, symbol: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut frontier = vec![symbol.to_string()];
        while let Some(target) = frontier.pop() {
            for (old, (new, _)) in &self.edges {
                if *new == target && old != symbol && !found.contains(old) {
                    found.push(old.clone());
                    frontier.push(old.clone());
                }
            }
        }
        found.sort();
        found
    }
}

/// Display form of a symbol with its former tickers, e.g. `ILLR ← AGBA`.
pub fn lineage_label(symbol: &str, former: &[String]) -> String {
    if former.is_empty() {
        symbol.to_string()
    } else {
        format!("{} ← {}", symbol, former.join(", "))
    }
}

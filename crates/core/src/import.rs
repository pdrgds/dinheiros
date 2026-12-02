use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::NaiveDate;

use crate::db::{queries, Database};
use crate::parsers::b3::{parse_b3_xlsx, UnhandledRow};
use crate::Transaction;

const QTY_EPSILON: f64 = 1e-6;

#[derive(Debug, Default)]
pub struct B3ImportSummary {
    pub tx_parsed: usize,
    pub tx_new: usize,
    /// Rows skipped because the same trade is already stored split into
    /// different rows (see `reshaped_duplicates`).
    pub tx_reshaped: usize,
    pub income_parsed: usize,
    pub income_new: usize,
    pub unhandled: Vec<UnhandledRow>,
}

impl B3ImportSummary {
    pub fn status_line(&self) -> String {
        let reshaped = if self.tx_reshaped > 0 {
            format!(", {} already stored as split/merged rows", self.tx_reshaped)
        } else {
            String::new()
        };
        let mut line = format!(
            "{} tx ({} new{}), {} income ({} new)",
            self.tx_parsed, self.tx_new, reshaped, self.income_parsed, self.income_new
        );

        let mut groups: Vec<(String, usize)> = Vec::new();
        for row in &self.unhandled {
            let label = format!("{} {}", row.movimentacao, row.symbol);
            match groups.iter_mut().find(|(l, _)| *l == label) {
                Some((_, n)) => *n += 1,
                None => groups.push((label, 1)),
            }
        }
        if !groups.is_empty() {
            let labels: Vec<String> = groups
                .into_iter()
                .map(|(l, n)| if n > 1 { format!("{l} ×{n}") } else { l })
                .collect();
            line.push_str(&format!(
                ". Not imported (unhandled type): {}",
                labels.join(", ")
            ));
        }
        line
    }
}

pub fn import_b3_xlsx(
    db: &Database,
    path: &Path,
) -> Result<B3ImportSummary, Box<dyn std::error::Error>> {
    let parsed = parse_b3_xlsx(path)?;
    let reshaped = reshaped_duplicates(db, &parsed.transactions)?;
    let mut summary = B3ImportSummary {
        tx_parsed: parsed.transactions.len(),
        tx_reshaped: reshaped.len(),
        income_parsed: parsed.income.len(),
        unhandled: parsed.unhandled,
        ..Default::default()
    };
    for (i, tx) in parsed.transactions.iter().enumerate() {
        if !reshaped.contains(&i) && queries::insert_transaction(db, tx)? {
            summary.tx_new += 1;
        }
    }
    for inc in &parsed.income {
        if queries::insert_income(db, inc)? {
            summary.income_new += 1;
        }
    }
    Ok(summary)
}

/// Indices of parsed trades that are already stored under a different row
/// split. B3 sometimes reports one trade as several same-day, same-price rows
/// and later merges them (or the reverse). The import hash covers quantity,
/// so the reshaped rows would otherwise be inserted a second time.
///
/// Within each (date, symbol, side, price) group, the rows whose hash is not
/// stored are duplicates when their total quantity equals the stored quantity
/// that no row of this file accounts for.
fn reshaped_duplicates(db: &Database, txs: &[Transaction]) -> rusqlite::Result<HashSet<usize>> {
    let mut groups: HashMap<(NaiveDate, &str, &str, u64), Vec<usize>> = HashMap::new();
    for (i, tx) in txs.iter().enumerate() {
        if let Some(price) = tx.unit_price {
            let key = (
                tx.date,
                tx.symbol.as_str(),
                tx.tx_type.as_str(),
                price.to_bits(),
            );
            groups.entry(key).or_default().push(i);
        }
    }

    let mut duplicates = HashSet::new();
    for idxs in groups.values() {
        let first = &txs[idxs[0]];
        let stored = queries::get_trades_at_price(
            db,
            &first.source,
            first.date,
            &first.symbol,
            &first.tx_type,
            first.unit_price.unwrap_or_default(),
        )?;
        let stored_hashes: HashSet<&str> = stored.iter().map(|t| t.import_hash.as_str()).collect();
        let file_hashes: HashSet<&str> =
            idxs.iter().map(|&i| txs[i].import_hash.as_str()).collect();

        let unknown: Vec<usize> = idxs
            .iter()
            .copied()
            .filter(|&i| !stored_hashes.contains(txs[i].import_hash.as_str()))
            .collect();
        let unknown_qty: f64 = unknown.iter().map(|&i| txs[i].quantity).sum();
        let unaccounted_qty: f64 = stored
            .iter()
            .filter(|t| !file_hashes.contains(t.import_hash.as_str()))
            .map(|t| t.quantity)
            .sum();

        if !unknown.is_empty()
            && unaccounted_qty > QTY_EPSILON
            && (unknown_qty - unaccounted_qty).abs() < QTY_EPSILON
        {
            duplicates.extend(unknown);
        }
    }
    Ok(duplicates)
}

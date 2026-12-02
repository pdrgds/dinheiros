mod common;

use chrono::NaiveDate;
use dinheiros_core::db::{queries, Database};
use dinheiros_core::import::{import_b3_xlsx, B3ImportSummary};
use dinheiros_core::parsers::b3::UnhandledRow;

const SELIC: &str = "Tesouro Selic 2031";

fn selic_qty(db: &Database) -> (usize, f64) {
    let txs: Vec<_> = queries::get_all_transactions(db)
        .unwrap()
        .into_iter()
        .filter(|t| t.symbol == SELIC)
        .collect();
    (txs.len(), txs.iter().map(|t| t.quantity).sum())
}

/// B3 first exported a sale as two rows, then later merged them into one.
/// The merged row has a new import hash but is the same trade.
#[test]
fn merged_row_after_split_rows_is_not_imported() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    #[rustfmt::skip]
    let split = common::write_b3_xlsx(tmp.path(), "split.xlsx", &[
        ("Debito", "19/05/2026", "Venda", SELIC, 0.24, 18946.08, 4547.06),
        ("Debito", "19/05/2026", "Venda", SELIC, 0.13, 18946.08, 2462.99),
    ]);
    #[rustfmt::skip]
    let merged = common::write_b3_xlsx(tmp.path(), "merged.xlsx", &[
        ("Debito", "19/05/2026", "Venda", SELIC, 0.37, 18946.08, 7010.05),
    ]);
    import_b3_xlsx(&db, &split).unwrap();

    let summary = import_b3_xlsx(&db, &merged).unwrap();

    assert_eq!(summary.tx_new, 0);
    assert_eq!(summary.tx_reshaped, 1);
    let (rows, qty) = selic_qty(&db);
    assert_eq!(rows, 2);
    assert!((qty - 0.37).abs() < 1e-9, "qty {qty}");
}

#[test]
fn split_rows_after_merged_row_are_not_imported() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    #[rustfmt::skip]
    let merged = common::write_b3_xlsx(tmp.path(), "merged.xlsx", &[
        ("Debito", "19/05/2026", "Venda", SELIC, 0.37, 18946.08, 7010.05),
    ]);
    #[rustfmt::skip]
    let split = common::write_b3_xlsx(tmp.path(), "split.xlsx", &[
        ("Debito", "19/05/2026", "Venda", SELIC, 0.24, 18946.08, 4547.06),
        ("Debito", "19/05/2026", "Venda", SELIC, 0.13, 18946.08, 2462.99),
    ]);
    import_b3_xlsx(&db, &merged).unwrap();

    let summary = import_b3_xlsx(&db, &split).unwrap();

    assert_eq!(summary.tx_new, 0);
    assert_eq!(summary.tx_reshaped, 2);
    let (rows, qty) = selic_qty(&db);
    assert_eq!(rows, 1);
    assert!((qty - 0.37).abs() < 1e-9, "qty {qty}");
}

/// A later export that adds a second, real trade on the same day at the same
/// price must still import it: only quantity already stored is a duplicate.
#[test]
fn new_trade_on_same_day_and_price_is_imported() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    #[rustfmt::skip]
    let first = common::write_b3_xlsx(tmp.path(), "first.xlsx", &[
        ("Debito", "19/05/2026", "Venda", SELIC, 0.24, 18946.08, 4547.06),
    ]);
    #[rustfmt::skip]
    let second = common::write_b3_xlsx(tmp.path(), "second.xlsx", &[
        ("Debito", "19/05/2026", "Venda", SELIC, 0.24, 18946.08, 4547.06),
        ("Debito", "19/05/2026", "Venda", SELIC, 0.13, 18946.08, 2462.99),
    ]);
    import_b3_xlsx(&db, &first).unwrap();

    let summary = import_b3_xlsx(&db, &second).unwrap();

    assert_eq!(summary.tx_new, 1);
    assert_eq!(summary.tx_reshaped, 0);
    let (rows, qty) = selic_qty(&db);
    assert_eq!(rows, 2);
    assert!((qty - 0.37).abs() < 1e-9, "qty {qty}");
}

#[test]
fn reimporting_same_file_adds_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    let path = common::write_b3_sample_xlsx(tmp.path());
    let first = import_b3_xlsx(&db, &path).unwrap();

    let second = import_b3_xlsx(&db, &path).unwrap();

    assert_eq!(first.tx_new, first.tx_parsed);
    assert_eq!(first.income_new, first.income_parsed);
    assert_eq!(second.tx_new, 0);
    assert_eq!(second.tx_reshaped, 0);
    assert_eq!(second.income_new, 0);
}

#[test]
fn summary_lists_unhandled_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    #[rustfmt::skip]
    let path = common::write_b3_xlsx(tmp.path(), "corp.xlsx", &[
        ("Credito", "31/03/2026", "Incorporação", "VRGL3 - VRGLINHAS", 28630.0, 0.0, 0.0),
    ]);

    let summary = import_b3_xlsx(&db, &path).unwrap();

    assert_eq!(summary.unhandled.len(), 1);
    assert_eq!(summary.unhandled[0].movimentacao, "Incorporação");
    assert_eq!(summary.unhandled[0].symbol, "VRGL3");
}

fn unhandled(movimentacao: &str, symbol: &str) -> UnhandledRow {
    UnhandledRow {
        date: NaiveDate::from_ymd_opt(2026, 3, 31).unwrap(),
        movimentacao: movimentacao.to_string(),
        symbol: symbol.to_string(),
    }
}

#[test]
fn status_line_with_only_counts() {
    let summary = B3ImportSummary {
        tx_parsed: 12,
        tx_new: 12,
        income_parsed: 2,
        income_new: 2,
        ..Default::default()
    };

    assert_eq!(summary.status_line(), "12 tx (12 new), 2 income (2 new)");
}

#[test]
fn status_line_reports_reshaped_and_groups_unhandled() {
    let summary = B3ImportSummary {
        tx_parsed: 17,
        tx_new: 4,
        tx_reshaped: 1,
        income_parsed: 0,
        income_new: 0,
        unhandled: vec![
            unhandled("Incorporação", "VRGL3"),
            unhandled("Retirada", "VRGL3"),
            unhandled("Rendimento", "PETR4"),
            unhandled("Rendimento", "PETR4"),
        ],
    };

    assert_eq!(
        summary.status_line(),
        "17 tx (4 new, 1 already stored as split/merged rows), 0 income (0 new). \
         Not imported (unhandled type): Incorporação VRGL3, Retirada VRGL3, Rendimento PETR4 ×2"
    );
}

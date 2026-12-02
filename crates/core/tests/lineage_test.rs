use chrono::NaiveDate;
use dinheiros_core::db::Database;
use dinheiros_core::portfolio::lineage::{lineage_label, Lineage};

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn add_lineage(db: &Database, old: &str, new: &str, date: &str) {
    db.conn()
        .execute(
            "INSERT INTO symbol_lineage (old_symbol, new_symbol, date) VALUES (?1, ?2, ?3)",
            rusqlite::params![old, new, date],
        )
        .unwrap();
}

#[test]
fn empty_lineage_returns_symbol_unchanged() {
    let db = Database::open_in_memory().unwrap();
    let lineage = Lineage::load(&db).unwrap();

    assert_eq!(lineage.canonical("AGBA", d(2024, 5, 2)), "AGBA");
    assert!(lineage.former_symbols("ILLR").is_empty());
}

#[test]
fn maps_old_symbol_on_or_before_date() {
    let db = Database::open_in_memory().unwrap();
    add_lineage(&db, "AGBA", "ILLR", "2024-10-16");
    let lineage = Lineage::load(&db).unwrap();

    assert_eq!(lineage.canonical("AGBA", d(2024, 5, 2)), "ILLR");
    assert_eq!(lineage.canonical("AGBA", d(2024, 10, 16)), "ILLR");
    assert_eq!(lineage.canonical("ILLR", d(2025, 7, 21)), "ILLR");
}

#[test]
fn keeps_old_symbol_after_date() {
    let db = Database::open_in_memory().unwrap();
    add_lineage(&db, "AGBA", "ILLR", "2024-10-16");
    let lineage = Lineage::load(&db).unwrap();

    assert_eq!(lineage.canonical("AGBA", d(2024, 10, 17)), "AGBA");
}

#[test]
fn resolves_two_hop_chain() {
    let db = Database::open_in_memory().unwrap();
    add_lineage(&db, "OLD", "MID", "2024-01-01");
    add_lineage(&db, "MID", "NEW", "2025-01-01");
    let lineage = Lineage::load(&db).unwrap();

    assert_eq!(lineage.canonical("OLD", d(2023, 6, 1)), "NEW");
    assert_eq!(lineage.canonical("MID", d(2024, 6, 1)), "NEW");
    assert_eq!(
        lineage.former_symbols("NEW"),
        vec!["MID".to_string(), "OLD".to_string()]
    );
    assert_eq!(lineage.former_symbols("MID"), vec!["OLD".to_string()]);
}

#[test]
fn cycle_terminates() {
    let db = Database::open_in_memory().unwrap();
    add_lineage(&db, "A", "B", "2030-01-01");
    add_lineage(&db, "B", "A", "2030-01-01");
    let lineage = Lineage::load(&db).unwrap();

    assert_eq!(lineage.canonical("A", d(2024, 1, 1)), "A");
    let former = lineage.former_symbols("A");
    assert_eq!(former, vec!["B".to_string()]);
}

#[test]
fn label_formats() {
    assert_eq!(lineage_label("ILLR", &[]), "ILLR");
    assert_eq!(lineage_label("ILLR", &["AGBA".to_string()]), "ILLR ← AGBA");
    assert_eq!(
        lineage_label("NEW", &["MID".to_string(), "OLD".to_string()]),
        "NEW ← MID, OLD"
    );
}

#[test]
fn rejects_malformed_date() {
    let db = Database::open_in_memory().unwrap();
    let result = db.conn().execute(
        "INSERT INTO symbol_lineage (old_symbol, new_symbol, date) VALUES ('AGBA', 'ILLR', '2024/10/16')",
        [],
    );
    assert!(result.is_err());
}

#[test]
fn self_mapping_row_is_inert() {
    let db = Database::open_in_memory().unwrap();
    add_lineage(&db, "A", "A", "2030-01-01");
    let lineage = Lineage::load(&db).unwrap();

    assert_eq!(lineage.canonical("A", d(2024, 1, 1)), "A");
    assert!(lineage.former_symbols("A").is_empty());
}

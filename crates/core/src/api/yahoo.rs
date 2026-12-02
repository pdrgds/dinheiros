use chrono::{Datelike, NaiveDate};
use yahoo_finance_api as yahoo;

/// Config value for `yahoo:<symbol>` that marks a holding with no Yahoo price feed.
pub const NO_FEED: &str = "none";

/// A single close, dated by the trading day it belongs to and quoted in the
/// listing's own currency (which can differ from the currency the position was
/// bought in, e.g. a USD-bought ETF whose Yahoo ticker trades in CHF).
#[derive(Debug, Clone)]
pub struct Quote {
    pub date: NaiveDate,
    pub close: f64,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct History {
    pub currency: Option<String>,
    pub closes: Vec<(NaiveDate, f64)>,
}

/// Fetch the most recent close for a symbol, dated by the day it was traded —
/// not by today, so a delisted or illiquid ticker can't pass off an old close
/// as today's price.
pub async fn fetch_current_price(symbol: &str) -> Result<Quote, Box<dyn std::error::Error>> {
    let provider = yahoo::YahooConnector::new()?;
    let response = provider.get_latest_quotes(symbol, "1d").await?;
    let quote = response.last_quote()?;
    Ok(Quote {
        date: timestamp_to_date(quote.timestamp)?,
        close: quote.close,
        currency: response.metadata()?.currency,
    })
}

/// Fetch daily closes for a date range. A window Yahoo has no data for comes
/// back as an empty history rather than an error, so callers can tell "this
/// ticker has nothing for these days" apart from a failed request.
pub async fn fetch_history(
    symbol: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<History, Box<dyn std::error::Error>> {
    let provider = yahoo::YahooConnector::new()?;

    let start = naive_date_to_offset_datetime(from);
    let end = naive_date_to_offset_datetime_eod(to);

    let response = match provider.get_quote_history(symbol, start, end).await {
        Ok(r) => r,
        Err(e) if is_empty_window(&e) => return Ok(History::default()),
        Err(e) => return Err(e.into()),
    };
    let quotes = match response.quotes() {
        Ok(q) => q,
        Err(e) if is_empty_window(&e) => Vec::new(),
        Err(e) => return Err(e.into()),
    };

    let mut closes = Vec::new();
    for q in &quotes {
        closes.push((timestamp_to_date(q.timestamp)?, q.close));
    }

    Ok(History {
        currency: response.metadata().ok().and_then(|m| m.currency),
        closes,
    })
}

/// Yahoo answers a window that holds no bars with either an empty chart or a
/// "Data doesn't exist for startDate…" error; both mean "nothing to fill here".
/// An unknown ticker ("No data found, symbol may be delisted") is a real error.
fn is_empty_window(err: &yahoo::YahooError) -> bool {
    match err {
        yahoo::YahooError::NoQuotes => true,
        yahoo::YahooError::ApiError(msg) => msg
            .description
            .as_deref()
            .is_some_and(|d| d.starts_with("Data doesn't exist")),
        _ => false,
    }
}

fn timestamp_to_date(timestamp: i64) -> Result<NaiveDate, Box<dyn std::error::Error>> {
    let dt = time::OffsetDateTime::from_unix_timestamp(timestamp)?;
    Ok(
        NaiveDate::from_ymd_opt(dt.year(), dt.month() as u32, dt.day() as u32)
            .ok_or("invalid date from timestamp")?,
    )
}

/// Map internal symbols to Yahoo Finance tickers.
/// "stock_br" assets: add ".SA" suffix (e.g., "PETR4" -> "PETR4.SA")
/// "gold" assets: return "GC=F"
/// For IBKR international stocks, checks the exchange stored in config
/// and adds the appropriate Yahoo suffix.
pub fn to_yahoo_symbol(symbol: &str, asset_type: &str) -> String {
    match asset_type {
        "stock_br" => format!("{}.SA", symbol),
        "gold" => "GC=F".to_string(),
        _ => symbol.to_string(),
    }
}

/// Like to_yahoo_symbol but also checks the DB for a stored exchange mapping.
///
/// A `yahoo:<symbol>` config entry overrides everything: its value is the Yahoo
/// ticker to use (e.g. a holding that moved to OTC), or [`NO_FEED`] for a
/// holding Yahoo has no prices for, which returns `None`.
pub fn to_yahoo_symbol_with_db(
    symbol: &str,
    asset_type: &str,
    db: &crate::db::Database,
) -> Option<String> {
    if let Ok(Some(ticker)) = crate::db::queries::get_config(db, &format!("yahoo:{}", symbol)) {
        return (ticker != NO_FEED).then_some(ticker);
    }

    match asset_type {
        "stock_br" => return Some(format!("{}.SA", symbol)),
        "gold" => return Some("GC=F".to_string()),
        _ => {}
    }

    // Check if we have an exchange mapping for this symbol
    let key = format!("exchange:{}", symbol);
    if let Ok(Some(exchange)) = crate::db::queries::get_config(db, &key) {
        if let Some(suffix) = ibkr_exchange_to_yahoo_suffix(&exchange) {
            return Some(format!("{}.{}", symbol, suffix));
        }
    }

    Some(symbol.to_string())
}

/// Map IBKR exchange codes to Yahoo Finance suffixes.
/// US exchanges return None (no suffix needed).
fn ibkr_exchange_to_yahoo_suffix(exchange: &str) -> Option<&'static str> {
    match exchange {
        "EBS" => Some("SW"),                      // SIX Swiss Exchange
        "SWB2" | "SWB" => Some("SG"),             // Stuttgart
        "FWB" | "FWB2" => Some("F"),              // Frankfurt
        "IBIS" | "IBIS2" | "XETRA" => Some("DE"), // Xetra
        "HEX" => Some("HE"),                      // Helsinki
        "CPH" => Some("CO"),                      // Copenhagen
        "AEB" => Some("AS"),                      // Amsterdam (Euronext)
        "SBF" => Some("PA"),                      // Paris (Euronext)
        "BM" => Some("MC"),                       // Madrid
        "LSE" => Some("L"),                       // London
        "TSE" => Some("TO"),                      // Toronto
        "ASX" => Some("AX"),                      // Australia
        _ => None, // US exchanges: NASDAQ, NYSE, AMEX, ARCA, BATS, PINK, etc.
    }
}

fn naive_date_to_offset_datetime(date: NaiveDate) -> time::OffsetDateTime {
    let td = time::Date::from_calendar_date(
        date.year(),
        time::Month::try_from(date.month() as u8).unwrap(),
        date.day() as u8,
    )
    .unwrap();
    td.with_hms(0, 0, 0).unwrap().assume_utc()
}

fn naive_date_to_offset_datetime_eod(date: NaiveDate) -> time::OffsetDateTime {
    let td = time::Date::from_calendar_date(
        date.year(),
        time::Month::try_from(date.month() as u8).unwrap(),
        date.day() as u8,
    )
    .unwrap();
    td.with_hms(23, 59, 59).unwrap().assume_utc()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{queries, Database};

    #[test]
    fn ibkr_xetra_etf_segment_maps_to_de_suffix() {
        let db = Database::open_in_memory().unwrap();
        queries::set_config(&db, "exchange:SPYL", "IBIS2").unwrap();
        assert_eq!(
            to_yahoo_symbol_with_db("SPYL", "stock_intl", &db).as_deref(),
            Some("SPYL.DE")
        );
    }

    #[test]
    fn override_replaces_the_derived_ticker() {
        let db = Database::open_in_memory().unwrap();
        queries::set_config(&db, "exchange:NVNI", "NASDAQ").unwrap();
        queries::set_config(&db, "yahoo:NVNI", "NVNIF").unwrap();
        assert_eq!(
            to_yahoo_symbol_with_db("NVNI", "stock_intl", &db).as_deref(),
            Some("NVNIF")
        );
    }

    #[test]
    fn override_none_marks_a_symbol_without_a_price_feed() {
        let db = Database::open_in_memory().unwrap();
        queries::set_config(&db, "yahoo:VRGL3", "none").unwrap();
        assert_eq!(to_yahoo_symbol_with_db("VRGL3", "stock_br", &db), None);
        assert_eq!(
            to_yahoo_symbol_with_db("BBAS3", "stock_br", &db).as_deref(),
            Some("BBAS3.SA")
        );
    }

    fn api_error(code: &str, description: &str) -> yahoo::YahooError {
        yahoo::YahooError::ApiError(
            serde_json::from_value(serde_json::json!({
                "code": code,
                "description": description,
            }))
            .unwrap(),
        )
    }

    #[test]
    fn empty_window_errors_are_recognised() {
        assert!(is_empty_window(&yahoo::YahooError::NoQuotes));
        assert!(is_empty_window(&api_error(
            "Bad Request",
            "Data doesn't exist for startDate = 1734998400, endDate = 1793404799",
        )));
        assert!(!is_empty_window(&api_error(
            "Not Found",
            "No data found, symbol may be delisted",
        )));
        assert!(!is_empty_window(&yahoo::YahooError::TooManyRequests(
            "chart".to_string()
        )));
    }
}

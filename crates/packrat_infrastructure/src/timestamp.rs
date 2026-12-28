use jiff_sqlx::{Timestamp, ToSqlx};
use packrat_domain::asset::AssetTimestamp;

pub fn from_db(timestamp: Timestamp) -> AssetTimestamp {
    timestamp.to_jiff().into()
}

pub fn to_db(timestamp: AssetTimestamp) -> Timestamp {
    jiff::Timestamp::from(timestamp).to_sqlx()
}

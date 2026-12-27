// SPDX-License-Identifier: Apache-2.0
//! The embedded migrations and the one way to run them, [`migrate`].
//!
//! sqlx records the SHA-384 of every applied migration in `_sqlx_migrations` and refuses to start when
//! the text of an applied migration has changed. The one exception is pinned, text by text: the
//! [`REWORDED`] migrations, whose `--` comments changed and whose statements did not.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

use sqlx::PgPool;
use sqlx::migrate::Migrator;

use ever_pay_core::{EverPayError, Result};

use crate::db_err;

/// The migrations as they are in the source.
static EMBEDDED: Migrator = sqlx::migrate!("./migrations");

/// An applied migration whose comments were reworded, with both checksums in hexadecimal.
#[derive(Debug, Clone, Copy)]
pub struct Reworded {
    /// The migration's version.
    pub version: i64,
    /// The checksum a database recorded when it applied the earlier text.
    pub earlier: &'static str,
    /// The checksum of the text in the source.
    pub current: &'static str,
}

/// The reworded migrations. Both checksums are pinned, so any further edit is refused like every other.
pub const REWORDED: &[Reworded] = &[
    Reworded {
        version: 20_261_106_000_001,
        earlier: "b108811a0a179879f192452531a70f6dede662bfda51d8a79a008f0119dd1fd34a5fdfe82eb11f6fba8fed577e256471",
        current: "b70d274dab35d364a883c68d8962438e6eb179f9dcadd557bb1222c8fe48f019a7e48708fd2ba2b58c6f205983a617f5",
    },
    Reworded {
        version: 20_261_206_000_001,
        earlier: "c39c8f52f5859ca91522d6528cbcd1ce632ae3390cafec3180508101964b4673b2392d4d3737d82ed8ba4a0b4a13047c",
        current: "06d25ed22c84ea5339cc1fd9f8c6cce1c2ef537de3d6354063a82aec21b88c9cca5ad95a6f3e12863d5b0dda58e5732b",
    },
];

/// Run the embedded migrations.
///
/// The recorded checksums are only read: a database keeps the ones it has, so an image with the earlier
/// text still starts on it.
pub async fn migrate(pool: &PgPool) -> Result<()> {
    for_database(&EMBEDDED, &recorded(pool).await?)
        .run(pool)
        .await
        .map_err(|e| EverPayError::Internal(format!("migrations: {e}")))
}

/// The checksum the database recorded for each applied version; empty on a new database.
async fn recorded(pool: &PgPool) -> Result<HashMap<i64, Vec<u8>>> {
    let exists: bool = sqlx::query_scalar("select to_regclass('_sqlx_migrations') is not null")
        .fetch_one(pool)
        .await
        .map_err(db_err)?;
    if !exists {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, Vec<u8>)> =
        sqlx::query_as("select version, checksum from _sqlx_migrations")
            .fetch_all(pool)
            .await
            .map_err(db_err)?;
    Ok(rows.into_iter().collect())
}

/// `embedded`, with the checksum this database recorded on the migrations that were only reworded since.
fn for_database(embedded: &Migrator, recorded: &HashMap<i64, Vec<u8>>) -> Migrator {
    let migrations = embedded
        .iter()
        .cloned()
        .map(|mut m| {
            if let Some(db) = recorded.get(&m.version)
                && only_reworded(m.version, db, &m.checksum)
            {
                m.checksum = Cow::Owned(db.clone());
            }
            m
        })
        .collect();
    Migrator::with_migrations(migrations)
}

/// Whether `recorded` and `source` are exactly the two checksums pinned for `version`.
fn only_reworded(version: i64, recorded: &[u8], source: &[u8]) -> bool {
    REWORDED
        .iter()
        .any(|r| r.version == version && hex(recorded) == r.earlier && hex(source) == r.current)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[cfg(test)]
mod tests {
    use super::{EMBEDDED, HashMap, Migrator, REWORDED, for_database, hex};

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .filter_map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
            .collect()
    }

    fn checksum(m: &Migrator, version: i64) -> String {
        m.iter()
            .find(|x| x.version == version)
            .map(|x| hex(&x.checksum))
            .unwrap_or_default()
    }

    #[test]
    fn every_pin_names_the_text_in_the_source() {
        let mut versions: Vec<i64> = REWORDED.iter().map(|r| r.version).collect();
        versions.dedup();
        assert_eq!(versions.len(), REWORDED.len(), "a migration is pinned once");
        for r in REWORDED {
            assert_eq!(checksum(&EMBEDDED, r.version), r.current, "{}", r.version);
            assert_ne!(r.earlier, r.current);
            assert_eq!(unhex(r.earlier).len(), 48, "{}", r.version);
        }
    }

    #[test]
    fn only_the_pinned_pair_takes_the_recorded_checksum() {
        for r in REWORDED {
            let holds = |sum: &str| HashMap::from([(r.version, unhex(sum))]);
            let earlier = for_database(&EMBEDDED, &holds(r.earlier));
            assert_eq!(checksum(&earlier, r.version), r.earlier);

            // the current text, a checksum nobody pinned, and a new database
            for other in [holds(r.current), holds(&"00".repeat(48)), HashMap::new()] {
                assert_eq!(
                    checksum(&for_database(&EMBEDDED, &other), r.version),
                    r.current
                );
            }

            // the same database, and a source text edited once more
            let edited = Migrator::with_migrations(
                EMBEDDED
                    .iter()
                    .cloned()
                    .map(|mut m| {
                        m.checksum = vec![7; 48].into();
                        m
                    })
                    .collect(),
            );
            assert_eq!(
                checksum(&for_database(&edited, &holds(r.earlier)), r.version),
                "07".repeat(48)
            );
        }
    }
}

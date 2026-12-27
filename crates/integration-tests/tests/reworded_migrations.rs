// SPDX-License-Identifier: Apache-2.0
//! Applied migrations whose comments were reworded (`ever_pay_db::REWORDED`), on real Postgres: a
//! database that recorded the earlier text migrates and keeps its rows, a new database migrates, and
//! any other checksum is still refused. Each test runs on its own throwaway database.

use ever_pay_db::sqlx::{self, PgPool};
use ever_pay_db::{REWORDED, migrate, test_pool};

type Res = Result<(), String>;

async fn recorded(pool: &PgPool) -> Result<Vec<(i64, String)>, String> {
    sqlx::query_as("select version, encode(checksum, 'hex') from _sqlx_migrations order by version")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())
}

async fn record(pool: &PgPool, version: i64, checksum_hex: &str) -> Res {
    let done =
        sqlx::query("update _sqlx_migrations set checksum = decode($1, 'hex') where version = $2")
            .bind(checksum_hex)
            .bind(version)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(format!("migration {version} is not recorded"))
    }
}

#[tokio::test]
async fn a_new_database_records_the_source_text() -> Res {
    let Some(pool) = test_pool().await else {
        return Ok(());
    };
    let rows = recorded(&pool).await?;
    for r in REWORDED {
        assert!(
            rows.contains(&(r.version, r.current.to_owned())),
            "{}",
            r.version
        );
    }
    migrate(&pool).await.map_err(|e| e.to_string())?;
    assert_eq!(recorded(&pool).await?, rows, "a second run changes nothing");
    Ok(())
}

#[tokio::test]
async fn a_database_that_applied_the_earlier_text_migrates_and_keeps_its_rows() -> Res {
    let Some(pool) = test_pool().await else {
        return Ok(());
    };
    // the state an image with the earlier text leaves behind
    for r in REWORDED {
        record(&pool, r.version, r.earlier).await?;
    }
    let before = recorded(&pool).await?;
    migrate(&pool).await.map_err(|e| e.to_string())?;
    assert_eq!(
        recorded(&pool).await?,
        before,
        "the recorded checksums are only read"
    );
    Ok(())
}

#[tokio::test]
async fn any_other_recorded_checksum_is_refused() -> Res {
    let Some(pool) = test_pool().await else {
        return Ok(());
    };
    let unknown = "00".repeat(48);
    let rows = recorded(&pool).await?;
    let plain = rows
        .iter()
        .map(|(v, _)| *v)
        .find(|v| REWORDED.iter().all(|r| r.version != *v))
        .ok_or("no migration outside the pinned list")?;
    let mut cases: Vec<(i64, String)> = REWORDED
        .iter()
        .map(|r| (r.version, unknown.clone()))
        .collect();
    // a migration nobody pinned, recorded with a pinned earlier checksum
    cases.push((plain, REWORDED[0].earlier.to_owned()));
    for (version, sum) in cases {
        let kept = rows
            .iter()
            .find(|(v, _)| *v == version)
            .map(|(_, s)| s.clone())
            .ok_or("not recorded")?;
        record(&pool, version, &sum).await?;
        let err = migrate(&pool)
            .await
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains("has been modified"), "{version}: {err}");
        record(&pool, version, &kept).await?;
    }
    migrate(&pool).await.map_err(|e| e.to_string())
}

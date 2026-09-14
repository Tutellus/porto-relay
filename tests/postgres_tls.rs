//! Opt-in TLS checks. The read-only check can also run against a session pooler.
use sqlx::{
    Connection, PgConnection,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::{str::FromStr, time::Duration};

fn options(variable: &str) -> PgConnectOptions {
    let url = std::env::var(variable).expect("TLS fixture URL must be supplied");
    let options = PgConnectOptions::from_str(&url).expect("invalid TLS fixture URL");
    assert!(matches!(options.get_ssl_mode(), PgSslMode::VerifyFull));
    options
}

async fn rejected(options: PgConnectOptions, expected: &str) {
    let result =
        tokio::time::timeout(Duration::from_secs(15), PgConnection::connect_with(&options))
            .await
            .expect("TLS rejection timed out");
    let error = match result {
        Ok(connection) => {
            let _ = connection.close().await;
            panic!("connection unexpectedly accepted");
        }
        Err(error) => error,
    };
    // Assert the cause; a refused TCP connection must not count as a TLS rejection.
    assert!(error.to_string().to_lowercase().contains(expected), "unexpected rejection category");
}

#[tokio::test]
#[ignore = "requires an explicitly supplied verify-full TLS database URL and CA"]
async fn verified_tls_read_only_reconnect() {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(15))
        .connect_with(options("RELAY_TLS_TEST_URL"))
        .await
        .expect("verified TLS connection failed");
    for _ in 0..3 {
        let mut connection = pool.acquire().await.expect("TLS pool acquire failed");
        sqlx::query("BEGIN READ ONLY")
            .execute(&mut *connection)
            .await
            .expect("read-only transaction failed");
        for value in [7_i32, 42] {
            let actual: i32 = sqlx::query_scalar("SELECT $1::int4")
                .bind(value)
                .fetch_one(&mut *connection)
                .await
                .expect("prepared statement failed");
            assert_eq!(actual, value);
        }
        sqlx::query("ROLLBACK").execute(&mut *connection).await.expect("rollback failed");
        // Close the physical client connection so the next iteration must negotiate TLS again.
        connection.close().await.expect("connection close failed");
    }
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires local TLS fixtures"]
async fn rejects_untrusted_ca() {
    let ca = std::env::var("RELAY_TLS_BAD_CA").expect("untrusted CA fixture required");
    rejected(options("RELAY_TLS_TEST_URL").ssl_root_cert(ca), "unknownissuer").await;
}

#[tokio::test]
#[ignore = "requires local TLS fixtures"]
async fn rejects_missing_ca() {
    let ca = std::env::var("RELAY_TLS_MISSING_CA").expect("missing CA fixture path required");
    rejected(options("RELAY_TLS_TEST_URL").ssl_root_cert(ca), "no such file").await;
}

#[tokio::test]
#[ignore = "requires local TLS fixtures"]
async fn rejects_hostname_mismatch() {
    rejected(options("RELAY_TLS_MISMATCH_URL"), "certificate not valid for name").await;
}

#[tokio::test]
#[ignore = "requires local plaintext fixture"]
async fn rejects_plaintext_server() {
    rejected(options("RELAY_TLS_PLAIN_URL"), "does not support tls").await;
}

#[tokio::test]
#[ignore = "terminates only a connection owned by this test in a disposable local fixture"]
async fn local_pool_recovers_after_terminated_connection() {
    assert_eq!(std::env::var("RELAY_TLS_LOCAL_FIXTURE").as_deref(), Ok("1"));
    let options = options("RELAY_TLS_TEST_URL");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(15))
        .connect_with(options.clone())
        .await
        .expect("local TLS pool failed");
    let old_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&pool)
        .await
        .expect("local backend lookup failed");
    let mut control = PgConnection::connect_with(&options).await.expect("local control failed");
    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1)")
        .bind(old_pid)
        .fetch_one(&mut control)
        .await
        .expect("local backend termination failed");
    assert!(terminated);
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (new_pid, ssl): (i32, bool) =
        sqlx::query_as("SELECT pid, ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
            .fetch_one(&pool)
            .await
            .expect("local pool did not reconnect");
    assert_ne!(old_pid, new_pid);
    assert!(ssl, "replacement connection must use TLS");
    control.close().await.expect("control close failed");
    pool.close().await;
}

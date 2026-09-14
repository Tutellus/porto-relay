//! Durable N02 admission contracts, shared by memory and PostgreSQL backends.
use alloy::{
    eips::eip1559::Eip1559Estimation,
    primitives::{Address, B256, U256},
};
use relay::{
    error::StorageError,
    interop::settler::SettlerId,
    storage::{BundleStatus, CallSubmission, InteropBundle, RelayStorage, StorageApi},
    transactions::{RelayTransaction, TxId},
    types::{Intent, Quote, rpc::BundleId},
};
use sqlx::PgPool;

fn transaction(chain_id: u64) -> RelayTransaction {
    RelayTransaction::new(
        Quote {
            chain_id,
            intent: Intent::latest().with_eoa(Address::random()),
            extra_payment: U256::ZERO,
            eth_price: U256::from(1),
            payment_token_decimals: 18,
            tx_gas: 100_000,
            native_fee_estimate: Eip1559Estimation {
                max_fee_per_gas: 1,
                max_priority_fee_per_gas: 1,
            },
            authorization_address: None,
            additional_authorization: None,
            orchestrator: Address::random(),
            fee_token_deficit: U256::ZERO,
            asset_deficits: Default::default(),
        },
        vec![],
        B256::random(),
    )
}

async fn contracts(storage: RelayStorage) -> eyre::Result<()> {
    let bundle_id = BundleId(B256::random());
    let fingerprint = B256::random();
    // Different random transaction IDs must still admit exactly one request under contention.
    let candidates: Vec<_> = (0..32).map(|_| transaction(1)).collect();
    let results = futures_util::future::join_all(candidates.iter().cloned().map(|tx| {
        let storage = storage.clone();
        tokio::spawn(async move {
            let known = storage.check_submission(bundle_id, fingerprint).await?;
            let admitted = storage
                .admit_submission(fingerprint, CallSubmission::Single { bundle_id, tx: &tx })
                .await?;
            assert!(!known || !admitted);
            Ok::<_, StorageError>(admitted)
        })
    }))
    .await;
    let winners: Vec<_> = results
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(winners.iter().filter(|&&winner| winner).count(), 1);
    let winner = &candidates[winners.iter().position(|&winner| winner).unwrap()];
    assert_eq!(storage.get_bundle_transactions(bundle_id).await?, vec![winner.id]);
    let queued = storage.read_queued_transactions(1).await?;
    assert_eq!(queued.iter().filter(|tx| candidates.iter().any(|c| c.id == tx.id)).count(), 1);
    assert!(storage.check_submission(bundle_id, fingerprint).await?);
    assert!(
        matches!(storage.admit_submission(B256::random(), CallSubmission::Single { bundle_id, tx: winner }).await, Err(StorageError::SubmissionConflict(id)) if id == bundle_id)
    );
    assert_eq!(storage.get_bundle_transactions(bundle_id).await?, vec![winner.id]);

    let legacy = BundleId(B256::random());
    storage.add_bundle_tx(legacy, winner.id).await?;
    assert!(
        matches!(storage.check_submission(legacy, fingerprint).await, Err(StorageError::LegacySubmission(id)) if id == legacy)
    );
    assert!(
        matches!(storage.admit_submission(fingerprint, CallSubmission::Single { bundle_id: legacy, tx: winner }).await, Err(StorageError::LegacySubmission(id)) if id == legacy)
    );
    assert_eq!(storage.read_submission_fingerprint(legacy).await?, None);
    assert_eq!(storage.get_bundle_transactions(legacy).await?, vec![winner.id]);

    // Multiple legs are legitimate. A replay must not reset Init/finished state or overwrite legs.
    let mut bundle = InteropBundle::new(BundleId(B256::random()), SettlerId::Simple);
    bundle.src_txs.push(transaction(1));
    bundle.dst_txs.push(transaction(2));
    bundle.fee_payer_tx = Some(transaction(3));
    assert!(storage.admit_submission(fingerprint, CallSubmission::Interop(&bundle)).await?);
    let mut expected: Vec<_> =
        CallSubmission::Interop(&bundle).transactions().iter().map(|tx| tx.id).collect();
    let mut actual = storage.get_bundle_transactions(bundle.id).await?;
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected);
    let original = storage.get_pending_bundle(bundle.id).await?.unwrap();
    assert_eq!(original.status, BundleStatus::Init);
    assert!(!storage.admit_submission(fingerprint, CallSubmission::Interop(&bundle)).await?);
    storage.update_pending_bundle_status(bundle.id, BundleStatus::Done).await?;
    storage.move_bundle_to_finished(bundle.id).await?;
    assert!(!storage.admit_submission(fingerprint, CallSubmission::Interop(&bundle)).await?);
    assert_eq!(storage.get_interop_status(bundle.id).await?, Some(BundleStatus::Done));
    assert!(storage.get_pending_bundle(bundle.id).await?.is_none());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn n02_memory_admission_contracts() -> eyre::Result<()> {
    contracts(RelayStorage::in_memory()).await
}

// Explicit opt-in avoids silently claiming a PostgreSQL pass without a database.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an isolated DATABASE_URL"]
async fn n02_postgres_admission_contracts() -> eyre::Result<()> {
    let url = std::env::var("DATABASE_URL")?;
    let pool = PgPool::connect(&url).await?;
    sqlx::migrate!().run(&pool).await?;
    let storage = RelayStorage::pg(pool.clone());
    contracts(storage.clone()).await?;

    // Force a failure after reservation and association inserts, at the txs unique constraint.
    let mut tx = transaction(5);
    storage.queue_transaction(&tx).await?;
    let id = BundleId(B256::random());
    let fingerprint = B256::random();
    assert!(
        storage
            .admit_submission(fingerprint, CallSubmission::Single { bundle_id: id, tx: &tx })
            .await
            .is_err()
    );
    assert_eq!(storage.read_submission_fingerprint(id).await?, None);
    assert!(storage.get_bundle_transactions(id).await?.is_empty());
    tx.id = TxId(B256::random());
    assert!(
        storage
            .admit_submission(fingerprint, CallSubmission::Single { bundle_id: id, tx: &tx })
            .await?
    );
    drop(storage);
    pool.close().await;
    // A new pool/storage instance sees both identity and durable queued work (no service notified).
    let reconnected_pool = PgPool::connect(&url).await?;
    let reconnected = RelayStorage::pg(reconnected_pool);
    assert!(reconnected.check_submission(id, fingerprint).await?);
    assert!(
        !reconnected
            .admit_submission(fingerprint, CallSubmission::Single { bundle_id: id, tx: &tx })
            .await?
    );
    assert_eq!(reconnected.get_bundle_transactions(id).await?, vec![tx.id]);
    assert_eq!(
        reconnected
            .read_queued_transactions(5)
            .await?
            .iter()
            .filter(|queued| queued.id == tx.id)
            .count(),
        1
    );
    Ok(())
}

#[sqlx::test(migrations = false)]
#[ignore = "requires an isolated DATABASE_URL with CREATE DATABASE"]
async fn n02_upgrade_from_31_preserves_existing_work(pool: PgPool) -> eyre::Result<()> {
    let latest = sqlx::migrate!();
    let old = sqlx::migrate::Migrator {
        migrations: std::borrow::Cow::Owned(
            latest.iter().filter(|m| m.version <= 31).cloned().collect(),
        ),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    old.run(&pool).await?;
    let storage = RelayStorage::pg(pool.clone());
    let tx = transaction(7);
    let id = BundleId(B256::random());
    storage.queue_transaction(&tx).await?;
    storage.add_bundle_tx(id, tx.id).await?;
    let before = serde_json::to_value(storage.read_queued_transactions(7).await?)?;
    latest.run(&pool).await?;
    latest.run(&pool).await?;
    assert_eq!(before, serde_json::to_value(storage.read_queued_transactions(7).await?)?);
    assert_eq!(storage.get_bundle_transactions(id).await?, vec![tx.id]);
    assert!(matches!(
        storage.check_submission(id, B256::random()).await,
        Err(StorageError::LegacySubmission(_))
    ));
    assert_eq!(storage.read_submission_fingerprint(id).await?, None);
    // An old binary cannot validate a newer schema. Rollback needs a pre-upgrade DB restore;
    // silently deleting admission identities would re-enable replay of completed requests.
    assert!(old.run(&pool).await.is_err());
    Ok(())
}

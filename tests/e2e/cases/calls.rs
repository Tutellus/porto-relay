//! Prepare calls related end-to-end test cases

use crate::e2e::{
    AuthKind, MockErc20, await_calls_status, cases::upgrade::upgrade_account_eagerly,
    environment::Environment, send_prepared_calls,
};
use alloy::{
    primitives::{Address, U256},
    sol_types::SolCall,
};
use futures_util::future::try_join_all;
use relay::{
    rpc::RelayApiClient,
    signers::Eip712PayLoadSigner,
    types::{
        Call, KeyType, KeyWith712Signer,
        rpc::{Meta, PrepareCallsCapabilities, PrepareCallsParameters, PrepareCallsResponse},
    },
};

#[tokio::test(flavor = "multi_thread")]
async fn calls_with_upgraded_account() -> eyre::Result<()> {
    // Upgrade environment EOA signer with the above admin keys.
    let env = Environment::setup().await?;

    let (signers, keys) = try_join_all(
        [KeyType::Secp256k1, KeyType::WebAuthnP256].into_iter().map(async |key_type| {
            let signer = KeyWith712Signer::random_admin(key_type).unwrap().unwrap();
            let auth = signer.to_authorized();
            Ok::<_, eyre::Report>((signer, auth))
        }),
    )
    .await?
    .into_iter()
    .collect::<(Vec<_>, Vec<_>)>();

    upgrade_account_eagerly(&env, &keys, &signers[0], AuthKind::Auth).await?;

    // Every key will sign a ERC20 transfer
    let erc20_transfer = Call {
        to: env.erc20,
        value: U256::ZERO,
        data: MockErc20::transferCall { recipient: Address::ZERO, amount: U256::from(10) }
            .abi_encode()
            .into(),
    };

    for signer in signers.iter() {
        let PrepareCallsResponse { context, digest, .. } = env
            .relay_endpoint
            .prepare_calls(PrepareCallsParameters {
                calls: vec![erc20_transfer.clone()],
                chain_id: env.chain_id(),
                from: Some(env.eoa.address()),
                capabilities: PrepareCallsCapabilities {
                    authorize_keys: Vec::new(), // todo: add test authorize "inline"
                    revoke_keys: Vec::new(),
                    meta: Meta { fee_payer: None, fee_token: Some(env.fee_token), nonce: None },
                    pre_calls: Vec::new(),
                    pre_call: false,
                    required_funds: vec![],
                },
                state_overrides: Default::default(),
                balance_overrides: Default::default(),
                key: Some(signer.to_call_key()),
            })
            .await?;

        // Sign Intent digest
        let signature = signer.sign_payload_hash(digest).await?;

        // Submit signed call
        let bundle_id = send_prepared_calls(&env, signer, signature, context).await?;

        // Wait for bundle to not be pending.
        let status = await_calls_status(&env, bundle_id).await?;
        assert!(status.status.is_final());
    }

    Ok(())
}

/// Reposting the same signed request must not change its confirmed status or add work.
#[tokio::test(flavor = "multi_thread")]
async fn n02_confirmed_replay_is_idempotent() -> eyre::Result<()> {
    use crate::e2e::EnvironmentConfig;
    use relay::{storage::StorageApi, types::rpc::CallStatusCode};
    let env =
        Environment::setup_with_config(EnvironmentConfig { num_chains: 1, ..Default::default() })
            .await?;
    let signer = KeyWith712Signer::random_admin(KeyType::Secp256k1).unwrap().unwrap();
    upgrade_account_eagerly(&env, &[signer.to_authorized()], &signer, AuthKind::Auth).await?;
    let PrepareCallsResponse { context, digest, .. } = env
        .relay_endpoint
        .prepare_calls(PrepareCallsParameters {
            calls: vec![Call {
                to: env.erc20,
                value: U256::ZERO,
                data: MockErc20::transferCall { recipient: Address::ZERO, amount: U256::from(10) }
                    .abi_encode()
                    .into(),
            }],
            chain_id: env.chain_id(),
            from: Some(env.eoa.address()),
            capabilities: PrepareCallsCapabilities {
                meta: Meta { fee_payer: None, fee_token: Some(env.fee_token), nonce: None },
                ..Default::default()
            },
            state_overrides: Default::default(),
            balance_overrides: Default::default(),
            key: Some(signer.to_call_key()),
        })
        .await?;
    let signature = signer.sign_payload_hash(digest).await?;
    let id = send_prepared_calls(&env, &signer, signature.clone(), context.clone()).await?;
    let before = await_calls_status(&env, id).await?;
    assert_eq!(before.status, CallStatusCode::Confirmed);
    let before_txs = env.relay_handle.storage.get_bundle_transactions(id).await?;
    assert_eq!(before_txs.len(), 1);
    assert_eq!(send_prepared_calls(&env, &signer, signature, context).await?, id);
    let after_txs = env.relay_handle.storage.get_bundle_transactions(id).await?;
    assert_eq!(after_txs, before_txs, "replay added another transaction association");
    let after = await_calls_status(&env, id).await?;
    assert_eq!(after.status, CallStatusCode::Confirmed);
    assert_eq!(serde_json::to_value(after.receipts)?, serde_json::to_value(before.receipts)?);
    Ok(())
}

//! Signature provider contracts for the maintained post-quantum algorithms.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use axvora_contracts::signature_provider_contract;
use axvora_crypto::{
    SignatureAlgorithm, SignatureProvider,
    ml_dsa::MlDsaSignatureProvider,
    slh_dsa::{SlhDsaAlgorithm, SlhDsaSignatureProvider},
};

#[test]
fn ml_dsa_signature_provider_satisfies_contract() {
    let provider = MlDsaSignatureProvider::generate(SignatureAlgorithm::MlDsa44)
        .expect("generate ML-DSA-44 key");
    assert_eq!(provider.algorithm(), SignatureAlgorithm::MlDsa44);
    signature_provider_contract(&provider);
}

#[test]
fn slh_dsa_signature_provider_round_trips() {
    // SLH-DSA uses a parallel provider surface (`SlhDsaAlgorithm`) so it does
    // not share `SignatureProvider` / `SignatureAlgorithm` with ML-DSA.
    let provider = SlhDsaSignatureProvider::generate(SlhDsaAlgorithm::Shake128f)
        .expect("generate SLH-DSA key");
    assert_eq!(provider.algorithm(), SlhDsaAlgorithm::Shake128f);
    assert_eq!(provider.algorithm().identifier(), "SLH-DSA-SHAKE-128f");
    assert!(!provider.verifying_key().is_empty());

    let message = b"axvora contract payload";
    let signature = provider.sign(message).expect("signing must succeed");
    provider
        .verify(message, &signature)
        .expect("verification must succeed");
    assert!(
        provider.verify(b"tampered", &signature).is_err(),
        "tampered message must fail closed"
    );
}

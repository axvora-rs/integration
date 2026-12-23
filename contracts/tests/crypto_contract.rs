//! Signature provider contracts for the maintained post-quantum algorithms.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use axvora_contracts::signature_provider_contract;
use axvora_crypto::{
    SignatureAlgorithm, SignatureProvider, ml_dsa::MlDsaSignatureProvider,
    slh_dsa::SlhDsaSignatureProvider,
};

#[test]
fn ml_dsa_signature_provider_satisfies_contract() {
    let provider = MlDsaSignatureProvider::generate(SignatureAlgorithm::MlDsa44)
        .expect("generate ML-DSA-44 key");
    assert_eq!(provider.algorithm(), SignatureAlgorithm::MlDsa44);
    signature_provider_contract(&provider);
}

#[test]
fn slh_dsa_signature_provider_satisfies_contract() {
    let provider = SlhDsaSignatureProvider::generate(SignatureAlgorithm::SlhDsaShake128f)
        .expect("generate SLH-DSA key");
    assert_eq!(provider.algorithm(), SignatureAlgorithm::SlhDsaShake128f);
    signature_provider_contract(&provider);
}

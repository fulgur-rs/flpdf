//! `QPDF_CRYPTO_PROVIDER` is read once, when the crypto registry is first
//! used. This file holds a single test so that it owns its process and the
//! environment variable cannot leak into other tests.

use flpdf::crypto_provider::CryptoProvider;

#[test]
fn qpdf_crypto_provider_selects_the_default_and_rejects_unknown_names() {
    std::env::set_var("QPDF_CRYPTO_PROVIDER", "no-such-provider");
    let error = CryptoProvider::get_impl().err().expect("unknown provider");
    assert_eq!(
        error.to_string(),
        flpdf::Error::Internal(
            "QPDFCryptoProvider: request to set default provider to unknown implementation \
             \"no-such-provider\""
                .to_owned()
        )
        .to_string()
    );

    // A failed setup is retried on the next use, as a C++ function-local
    // static whose constructor threw.
    std::env::set_var("QPDF_CRYPTO_PROVIDER", "native");
    assert_eq!(CryptoProvider::get_default_provider().unwrap(), "native");
    assert!(CryptoProvider::get_impl().is_ok());
}

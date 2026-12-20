//! Registry of crypto implementations.
//!
//! qpdf correspondence: `libqpdf/QPDFCryptoProvider.cc`, with a lock in place of the static singleton.
//!
//! This is qpdf's `QPDFCryptoProvider` (`include/qpdf/QPDFCryptoProvider.hh`,
//! `libqpdf/QPDFCryptoProvider.cc`). Built-in implementations are registered
//! when the registry is first used:
//!
//! - `native`: always present. flpdf's pure-Rust implementation, which also
//!   builds for WebAssembly.
//! - `openssl`: present when flpdf is built with the `crypto-openssl` feature.
//!
//! The default is qpdf's preference order among the registered
//! implementations (`openssl` before `native`), unless the
//! `QPDF_CRYPTO_PROVIDER` environment variable names another one, as in qpdf.
//!
//! Deviation (B): qpdf's process-wide static instance becomes a
//! `Mutex`-guarded global, so the registry is also safe to use from several
//! threads. qpdf's methods are documented as not thread-safe; the lock only
//! adds safety and changes no output.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::crypto_impl::CryptoImpl;
use crate::{Error, Result};

type ProviderFn = Arc<dyn Fn() -> Box<dyn CryptoImpl> + Send + Sync>;

struct Members {
    default_provider: String,
    providers: BTreeMap<String, ProviderFn>,
}

static INSTANCE: Mutex<Option<Members>> = Mutex::new(None);

/// Name of the default implementation when `QPDF_CRYPTO_PROVIDER` is unset:
/// qpdf's `DEFAULT_CRYPTO`, chosen by its build in the order gnutls, openssl,
/// native (`libqpdf/CMakeLists.txt:257-267`). flpdf has no gnutls backend.
#[cfg(feature = "crypto-openssl")]
const DEFAULT_CRYPTO: &str = "openssl";
#[cfg(not(feature = "crypto-openssl"))]
const DEFAULT_CRYPTO: &str = "native";

/// Access to the registered crypto implementations, as qpdf's
/// `QPDFCryptoProvider`. All methods are associated functions on a
/// process-wide registry.
pub struct CryptoProvider {
    _private: (),
}

impl CryptoProvider {
    /// Return a new instance of the default implementation.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when the registry could not be set up
    /// because `QPDF_CRYPTO_PROVIDER` names an unknown implementation, or
    /// when no default is set.
    pub fn get_impl() -> Result<Box<dyn CryptoImpl>> {
        let provider = Self::get_impl_from(
            Self::get_instance()?
                .as_ref()
                .expect("get_instance initializes"),
        )?; // cov:ignore: the default is never empty; setting it rejects unknown names
        Ok(provider())
    }

    /// The body of qpdf `QPDFCryptoProvider::getImpl()` (`QPDFCryptoProvider.cc:17-25`).
    /// Returns the constructor; the caller runs it after releasing the lock,
    /// so a constructor may itself ask the registry for an implementation.
    fn get_impl_from(members: &Members) -> Result<ProviderFn> {
        if members.default_provider.is_empty() {
            return Err(Error::Internal(
                "QPDFCryptoProvider::getImpl called with no default provider.".to_owned(),
            ));
        }
        Self::get_impl_internal(members, &members.default_provider)
    }

    /// Return a new instance of the implementation registered as `name`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when no implementation has that name.
    pub fn get_impl_named(name: &str) -> Result<Box<dyn CryptoImpl>> {
        let provider = Self::get_impl_internal(
            Self::get_instance()?
                .as_ref()
                .expect("get_instance initializes"),
            name,
        )?;
        Ok(provider())
    }

    /// Register `T` under `name`, replacing any implementation of that name.
    /// Each [`Self::get_impl`] call constructs a fresh `T::default()`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when the registry could not be set up.
    pub fn register_impl<T: CryptoImpl + Default + 'static>(name: &str) -> Result<()> {
        let mut instance = Self::get_instance()?;
        Self::register_impl_internal::<T>(
            instance.as_mut().expect("get_instance initializes"),
            name,
        );
        Ok(())
    }

    /// Make the implementation registered as `name` the default.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when no implementation has that name.
    pub fn set_default_provider(name: &str) -> Result<()> {
        let mut instance = Self::get_instance()?;
        Self::set_default_provider_internal(
            instance.as_mut().expect("get_instance initializes"),
            name,
        )
    }

    /// Return the names of the registered implementations, sorted.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when the registry could not be set up.
    pub fn get_registered_impls() -> Result<BTreeSet<String>> {
        let instance = Self::get_instance()?;
        Ok(instance
            .as_ref()
            .expect("get_instance initializes")
            .providers
            .keys()
            .cloned()
            .collect())
    }

    /// Return the name of the default implementation.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Internal`] when the registry could not be set up.
    pub fn get_default_provider() -> Result<String> {
        let instance = Self::get_instance()?;
        Ok(instance
            .as_ref()
            .expect("get_instance initializes")
            .default_provider
            .clone())
    }

    /// The registry, set up on first use as qpdf's constructor does
    /// (`QPDFCryptoProvider.cc:46-64`). A failed setup leaves it unset, so
    /// the next call tries again, as a C++ function-local static whose
    /// constructor threw.
    fn get_instance() -> Result<MutexGuard<'static, Option<Members>>> {
        let mut guard = INSTANCE.lock().unwrap_or_else(|poison| poison.into_inner());
        if guard.is_none() {
            *guard = Some(Self::new_members(
                std::env::var_os("QPDF_CRYPTO_PROVIDER")
                    .map(|value| value.to_string_lossy().into_owned()),
            )?);
        }
        Ok(guard)
    }

    /// qpdf `QPDFCryptoProvider::QPDFCryptoProvider` (`QPDFCryptoProvider.cc:46-64`)
    /// with the value of `QPDF_CRYPTO_PROVIDER`, if set.
    fn new_members(env_default: Option<String>) -> Result<Members> {
        let mut members = Members {
            default_provider: String::new(),
            providers: BTreeMap::new(),
        };
        Self::register_impl_internal::<crate::crypto_native::CryptoNative>(&mut members, "native");
        #[cfg(feature = "crypto-openssl")]
        Self::register_impl_internal::<crate::crypto_openssl::CryptoOpenssl>(
            &mut members,
            "openssl",
        );
        let default_crypto = env_default.unwrap_or_else(|| DEFAULT_CRYPTO.to_owned());
        Self::set_default_provider_internal(&mut members, &default_crypto)?;
        Ok(members)
    }

    fn get_impl_internal(members: &Members, name: &str) -> Result<ProviderFn> {
        match members.providers.get(name) {
            Some(provider) => Ok(Arc::clone(provider)),
            None => Err(Error::Internal(format!(
                "QPDFCryptoProvider requested unknown implementation \"{name}\""
            ))),
        }
    }

    fn register_impl_internal<T: CryptoImpl + Default + 'static>(
        members: &mut Members,
        name: &str,
    ) {
        members.providers.insert(
            name.to_owned(),
            Arc::new(|| Box::new(T::default()) as Box<dyn CryptoImpl>),
        );
    }

    fn set_default_provider_internal(members: &mut Members, name: &str) -> Result<()> {
        if !members.providers.contains_key(name) {
            return Err(Error::Internal(format!(
                "QPDFCryptoProvider: request to set default provider to unknown implementation \"{name}\""
            )));
        }
        members.default_provider = name.to_owned();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto_impl::{Md5Digest, RIJNDAEL_BUF_SIZE};

    /// A stand-in implementation that only answers MD5 with a fixed digest.
    #[derive(Default)]
    struct Fixed;

    impl CryptoImpl for Fixed {
        fn provide_random_data(&mut self, data: &mut [u8]) -> Result<()> {
            data.fill(7);
            Ok(())
        }
        fn md5_init(&mut self) -> Result<()> {
            Ok(())
        }
        fn md5_update(&mut self, _data: &[u8]) -> Result<()> {
            Ok(())
        }
        fn md5_finalize(&mut self) -> Result<()> {
            Ok(())
        }
        fn md5_digest(&mut self) -> Md5Digest {
            [0xab; 16]
        }
        // cov:ignore-start: the remaining operations are never called on this stand-in
        fn sha2_init(&mut self, _bits: i32) -> Result<()> {
            Ok(())
        }
        fn sha2_update(&mut self, _data: &[u8]) -> Result<()> {
            Ok(())
        }
        fn sha2_finalize(&mut self) -> Result<()> {
            Ok(())
        }
        fn sha2_digest(&mut self) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }
        fn rc4_init(&mut self, _key: &[u8]) -> Result<()> {
            Ok(())
        }
        fn rc4_process(&mut self, _data: &mut [u8]) -> Result<()> {
            Ok(())
        }
        fn rc4_finalize(&mut self) -> Result<()> {
            Ok(())
        }
        fn rijndael_init(
            &mut self,
            _encrypt: bool,
            _key: &[u8],
            _cbc_mode: bool,
            _cbc_block: [u8; RIJNDAEL_BUF_SIZE],
        ) -> Result<()> {
            Ok(())
        }
        fn rijndael_process(
            &mut self,
            _input: &[u8; RIJNDAEL_BUF_SIZE],
            _output: &mut [u8; RIJNDAEL_BUF_SIZE],
        ) -> Result<()> {
            Ok(())
        }
        fn rijndael_finalize(&mut self) -> Result<()> {
            Ok(())
        }
        // cov:ignore-end
    }

    #[test]
    fn built_in_implementations_are_registered_with_qpdfs_default() {
        let registered = CryptoProvider::get_registered_impls().unwrap();
        assert!(registered.contains("native"));
        assert_eq!(
            registered.contains("openssl"),
            cfg!(feature = "crypto-openssl")
        );
        let members = CryptoProvider::new_members(None).unwrap();
        assert_eq!(members.default_provider, DEFAULT_CRYPTO);
        let members = CryptoProvider::new_members(Some("native".to_owned())).unwrap();
        assert_eq!(members.default_provider, "native");
    }

    #[test]
    fn unknown_names_are_logic_errors_with_qpdfs_messages() {
        let message = |error: Error| match error {
            Error::Internal(message) => Some(message),
            _ => None,
        };
        let unknown_default = Some(
            "QPDFCryptoProvider: request to set default provider to unknown implementation \"bogus\""
                .to_owned(),
        );
        assert_eq!(
            message(
                CryptoProvider::new_members(Some("bogus".to_owned()))
                    .err()
                    .unwrap()
            ),
            unknown_default
        );
        assert_eq!(
            message(CryptoProvider::get_impl_named("bogus").err().unwrap()),
            Some("QPDFCryptoProvider requested unknown implementation \"bogus\"".to_owned())
        );
        assert_eq!(
            message(CryptoProvider::set_default_provider("bogus").unwrap_err()),
            unknown_default
        );
        assert_eq!(message(Error::System(String::new())), None);
    }

    #[test]
    fn a_registered_implementation_can_be_requested_by_name() {
        CryptoProvider::register_impl::<Fixed>("test-fixed").unwrap();
        assert!(CryptoProvider::get_registered_impls()
            .unwrap()
            .contains("test-fixed"));
        let mut crypto = CryptoProvider::get_impl_named("test-fixed").unwrap();
        crypto.md5_init().unwrap();
        crypto.md5_update(b"ignored").unwrap();
        crypto.md5_finalize().unwrap();
        assert_eq!(crypto.md5_digest(), [0xab; 16]);
        let mut random = [0; 3];
        crypto.provide_random_data(&mut random).unwrap();
        assert_eq!(random, [7; 3]);
        // Setting the default to the one already in force changes nothing
        // the other tests in this process can observe.
        let current = CryptoProvider::get_default_provider().unwrap();
        CryptoProvider::set_default_provider(&current).unwrap();
        assert_eq!(CryptoProvider::get_default_provider().unwrap(), current);
        let mut md5 = CryptoProvider::get_impl().unwrap();
        md5.md5_init().unwrap();
        md5.md5_finalize().unwrap();
        assert_eq!(
            hex::encode(md5.md5_digest()),
            "d41d8cd98f00b204e9800998ecf8427e"
        );
    }

    #[test]
    fn an_empty_default_is_reported() {
        let mut members = CryptoProvider::new_members(None).unwrap();
        members.default_provider.clear();
        assert!(matches!(
            CryptoProvider::get_impl_from(&members),
            Err(Error::Internal(message))
                if message == "QPDFCryptoProvider::getImpl called with no default provider."
        ));
    }
}

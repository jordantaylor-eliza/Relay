use std::sync::Arc;

use data_encoding::HEXLOWER_PERMISSIVE;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use sha2::{Digest, Sha512};
use x509_parser::parse_x509_certificate;

use crate::transport::{ConnectionError, tls_builder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin([u8; 64]);

impl Pin {
    pub fn parse(hex: &str) -> Result<Self, ConnectionError> {
        let mut digest = [0; 64];
        if hex.len() != digest.len() * 2 {
            return Err(ConnectionError::InvalidPin);
        }
        HEXLOWER_PERMISSIVE
            .decode_mut(hex.as_bytes(), &mut digest)
            .map_err(|_| ConnectionError::InvalidPin)?;
        Ok(Self(digest))
    }

    pub fn for_leaf(leaf: &CertificateDer<'_>) -> Result<Self, ConnectionError> {
        let cert = webpki::EndEntityCert::try_from(leaf).map_err(|_| ConnectionError::Workspace)?;
        Ok(Self::from_cert(&cert))
    }

    fn from_cert(cert: &webpki::EndEntityCert<'_>) -> Self {
        Self(Sha512::digest(cert.subject_public_key_info().as_ref()).into())
    }

    pub fn hex(self) -> String {
        data_encoding::HEXLOWER.encode(&self.0)
    }

    pub fn tls(self) -> Result<ClientConfig, ConnectionError> {
        let builder = tls_builder()?;
        let signatures = builder.crypto_provider().signature_verification_algorithms;
        let mut tls = builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedLeaf {
                digest: self,
                signatures,
            }))
            .with_no_client_auth();
        tls.resumption = rustls::client::Resumption::disabled();
        Ok(tls)
    }
}

#[derive(Debug)]
struct PinnedLeaf {
    digest: Pin,
    signatures: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedLeaf {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let bad_encoding = || Error::InvalidCertificate(CertificateError::BadEncoding);
        let cert = webpki::EndEntityCert::try_from(leaf).map_err(|_| bad_encoding())?;
        if Pin::from_cert(&cert) != self.digest {
            return Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        cert.verify_is_valid_for_subject_name(name)
            .map_err(|_| Error::InvalidCertificate(CertificateError::NotValidForName))?;
        let (_, decoded) = parse_x509_certificate(leaf.as_ref()).map_err(|_| bad_encoding())?;
        let now = i64::try_from(now.as_secs()).map_err(|_| bad_encoding())?;
        let validity = decoded.validity();
        if now < validity.not_before.timestamp() {
            return Err(Error::InvalidCertificate(CertificateError::NotValidYet));
        }
        if now > validity.not_after.timestamp() {
            return Err(Error::InvalidCertificate(CertificateError::Expired));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("Relay requires TLS 1.3".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, signature, &self.signatures)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.signatures.supported_schemes()
    }
}

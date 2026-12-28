//! Group calls: MatrixRTC signalling over Matrix, media over a LiveKit SFU.
pub mod backdrop;
pub mod engine;
pub mod legacy;
pub mod signal;
pub mod video;

/// Picks the cryptography for encrypted connections to media servers. Without a choice the first such connection panics,
/// as there is more than one kind in this program.
pub fn prepare() { let _ = rustls::crypto::aws_lc_rs::default_provider().install_default(); }

/// Runs a call to its end and says what went wrong. Even one that breaks down has to end, or the window would show it for ever.
async fn finish(call: impl Future<Output = anyhow::Result<()>> + Send + 'static) -> Option<String> {
    match tokio::spawn(call).await {
        Ok(ended) => ended.err().map(|e| format!("Call ended: {e:#}")),
        Err(e) => { tracing::error!("a call broke down: {e}"); Some("Call ended: something in Tessera broke down".into()) }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn encrypted_connections_have_their_cryptography() {
        super::prepare();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    #[tokio::test]
    async fn a_call_that_breaks_down_still_ends() {
        assert_eq!(super::finish(async { Ok(()) }).await, None);
        assert_eq!(super::finish(async { anyhow::bail!("no media") }).await.as_deref(), Some("Call ended: no media"));
        assert!(super::finish(async { panic!("on purpose") }).await.is_some_and(|e| e.starts_with("Call ended")));
    }
}

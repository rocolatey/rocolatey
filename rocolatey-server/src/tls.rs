// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use rocolatey_lib::server::authorization;
use rocolatey_lib::server::ServerTlsConfig;
use rustls::server::{ClientCertVerified, ClientCertVerifier};
use rustls::{Certificate, DistinguishedName, Error as TlsError, ServerConfig};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;
use warp::hyper::server::accept::Accept;
use warp::hyper::service::{make_service_fn, service_fn, Service};
use warp::hyper::Server;

use crate::authorized_keys_runtime::AuthorizedKeysRuntime;

/// Requires a client certificate and proves possession during TLS handshake.
/// Authorization (fingerprint enrollment / emergency override) is enforced in the
/// HTTP layer so the server can return structured deny responses.
struct RequireClientCertVerifier;

impl ClientCertVerifier for RequireClientCertVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn client_auth_root_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &Certificate,
        _intermediates: &[Certificate],
        _now: std::time::SystemTime,
    ) -> Result<ClientCertVerified, TlsError> {
        Ok(ClientCertVerified::assertion())
    }
}

fn build_tls_acceptor(
    cert_path: &Path,
    key_path: &Path,
    _runtime: AuthorizedKeysRuntime,
) -> Result<TlsAcceptor, Box<dyn std::error::Error + Send + Sync>> {
    let cert_pem = std::fs::read(cert_path)?;
    let key_pem = std::fs::read(key_path)?;

    let certs: Vec<Certificate> = rustls_pemfile::certs(&mut &cert_pem[..])
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        .into_iter()
        .map(|der| Certificate(der.as_ref().to_vec()))
        .collect();
    if certs.is_empty() {
        return Err("no certificates found in server cert PEM".into());
    }

    let mut pkcs8_keys = rustls_pemfile::pkcs8_private_keys(&mut &key_pem[..])
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let key = if let Some(k) = pkcs8_keys.pop() {
        rustls::PrivateKey(k.secret_pkcs8_der().to_vec())
    } else {
        let mut rsa_keys = rustls_pemfile::rsa_private_keys(&mut &key_pem[..])
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let k = rsa_keys
            .pop()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no private key found"))?;
        rustls::PrivateKey(k.secret_pkcs1_der().to_vec())
    };

    let mut config = ServerConfig::builder()
        .with_safe_defaults()
        .with_client_cert_verifier(Arc::new(RequireClientCertVerifier))
        .with_single_cert(certs, key)?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    Ok(TlsAcceptor::from(Arc::new(config)))
}

type HandshakeFuture = Pin<
    Box<
        dyn Future<
                Output = (
                    Result<TlsStream<TcpStream>, io::Error>,
                    std::net::SocketAddr,
                ),
            > + Send,
    >,
>;

struct TlsIncoming {
    listener: tokio::net::TcpListener,
    acceptor: TlsAcceptor,
    handshake: Option<HandshakeFuture>,
}

impl TlsIncoming {
    async fn bind(addr: std::net::SocketAddr, acceptor: TlsAcceptor) -> io::Result<Self> {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        Ok(Self {
            listener,
            acceptor,
            handshake: None,
        })
    }

    fn local_addr(&self) -> io::Result<std::net::SocketAddr> {
        self.listener.local_addr()
    }
}

pub struct PeerTlsStream {
    inner: TlsStream<TcpStream>,
    peer_fingerprint: Option<String>,
}

impl AsyncRead for PeerTlsStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for PeerTlsStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl Accept for TlsIncoming {
    type Conn = PeerTlsStream;
    type Error = io::Error;

    fn poll_accept(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Self::Conn, Self::Error>>> {
        let this = self.get_mut();
        loop {
            if let Some(fut) = &mut this.handshake {
                let (res, remote_addr) = match Pin::new(fut).poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(r) => r,
                };
                this.handshake = None;
                match res {
                    Ok(stream) => {
                        let peer_fingerprint = stream
                            .get_ref()
                            .1
                            .peer_certificates()
                            .and_then(|certs| certs.first())
                            .and_then(|cert| {
                                authorization::fingerprint_cert_der(cert.as_ref()).ok()
                            });
                        let _ = remote_addr;
                        return Poll::Ready(Some(Ok(PeerTlsStream {
                            inner: stream,
                            peer_fingerprint,
                        })));
                    }
                    Err(e) => {
                        eprintln!("[TLS] handshake rejected: {}", e);
                        continue;
                    }
                }
            }

            match Pin::new(&mut this.listener).poll_accept(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Some(Err(e))),
                Poll::Ready(Ok((socket, addr))) => {
                    let accept = this.acceptor.clone();
                    this.handshake = Some(Box::pin(async move {
                        let res = accept.accept(socket).await;
                        (res, addr)
                    }));
                }
            }
        }
    }
}

pub fn load_server_tls_config(
    cert_path: &Path,
    key_path: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cert_pem = std::fs::read(cert_path)?;
    let key_pem = std::fs::read(key_path)?;
    let certs = rustls_pemfile::certs(&mut &cert_pem[..]).collect::<Result<Vec<_>, _>>()?;
    if certs.is_empty() {
        return Err("no certificates found in server cert PEM".into());
    }
    let mut keys =
        rustls_pemfile::pkcs8_private_keys(&mut &key_pem[..]).collect::<Result<Vec<_>, _>>()?;
    if keys.pop().is_none() {
        let mut rsa =
            rustls_pemfile::rsa_private_keys(&mut &key_pem[..]).collect::<Result<Vec<_>, _>>()?;
        if rsa.pop().is_none() {
            return Err("no private key found".into());
        }
    }
    let _ = key_pem;
    Ok(())
}

pub async fn serve_mtls<F>(
    filter: F,
    addr: std::net::SocketAddr,
    cert_path: &Path,
    key_path: &Path,
    runtime: AuthorizedKeysRuntime,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    F: warp::Filter + Clone + Send + Sync + 'static,
    F::Extract: warp::Reply,
{
    serve_mtls_with_shutdown(
        filter,
        addr,
        cert_path,
        key_path,
        runtime,
        std::future::pending(),
    )
    .await
}

pub async fn serve_mtls_with_shutdown<F, S>(
    filter: F,
    addr: std::net::SocketAddr,
    cert_path: &Path,
    key_path: &Path,
    runtime: AuthorizedKeysRuntime,
    signal: S,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    F: warp::Filter + Clone + Send + Sync + 'static,
    F::Extract: warp::Reply,
    S: Future<Output = ()> + Send + 'static,
{
    let acceptor = build_tls_acceptor(cert_path, key_path, runtime)?;
    let incoming = TlsIncoming::bind(addr, acceptor).await?;
    let local_addr = incoming.local_addr()?;
    println!(" server listening on https://{}", local_addr);

    let make_svc = make_service_fn(move |conn: &PeerTlsStream| {
        let peer_fingerprint = conn.peer_fingerprint.clone();
        let svc = warp::service(filter.clone());
        async move {
            Ok::<_, std::convert::Infallible>(service_fn(
                move |mut req: warp::hyper::Request<warp::hyper::Body>| {
                    if let Some(fp) = &peer_fingerprint {
                        if let Ok(v) = warp::hyper::header::HeaderValue::from_str(fp) {
                            req.headers_mut().insert(
                                warp::hyper::header::HeaderName::from_static(
                                    "x-roco-client-fingerprint",
                                ),
                                v,
                            );
                        }
                    }
                    let mut svc = svc.clone();
                    async move { svc.call(req).await }
                },
            ))
        }
    });

    Server::builder(incoming)
        .serve(make_svc)
        .with_graceful_shutdown(signal)
        .await?;
    Ok(())
}

pub fn tls_materials_exist(cert_path: &Path, key_path: &Path) -> bool {
    cert_path.exists() && key_path.exists()
}

pub fn ensure_server_tls_materials() -> Result<(), Box<dyn std::error::Error>> {
    let config = ServerTlsConfig::default();
    rocolatey_lib::bootstrap::bootstrap_server_tls(&config)
}

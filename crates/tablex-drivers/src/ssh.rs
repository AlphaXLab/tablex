//! Local SSH port-forward tunnels (russh).
//!
//! When a connection has `over_ssh`, drivers connect to `127.0.0.1:<ephemeral>`
//! and this module forwards that TCP stream through the bastion to the real
//! database host/port. Dropping [`SshTunnel`] tears the forward down.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use russh::client::{self, Handle};
use russh::ChannelMsg;
use russh_keys::key;
use tablex_core::{ConnectionConfig, Error, Result, SshAuthMethod};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex};
use tokio::task::JoinHandle;

/// Keep-alive handle for an open local forward. Dropping it stops the listener.
pub struct SshTunnel {
    pub local_addr: SocketAddr,
    _session: Arc<Mutex<Handle<SshHandler>>>,
    stop: Option<oneshot::Sender<()>>,
    accept_task: Option<JoinHandle<()>>,
}

impl SshTunnel {
    pub fn local_port(&self) -> u16 {
        self.local_addr.port()
    }
}

impl Drop for SshTunnel {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
    }
}

pub struct SshHandler;

#[async_trait]
impl client::Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &key::PublicKey,
    ) -> std::result::Result<bool, Self::Error> {
        Ok(true)
    }
}

/// Open a local ephemeral port that forwards through SSH to `target_host:target_port`.
pub async fn open_tunnel(
    config: &ConnectionConfig,
    target_host: &str,
    target_port: u16,
) -> Result<SshTunnel> {
    if !config.engine.supports_ssh() {
        return Err(Error::msg("SSH tunneling is not supported for this engine"));
    }
    let ssh_host = config.ssh_host.trim();
    if ssh_host.is_empty() {
        return Err(Error::msg("SSH: host is required"));
    }
    let ssh_user = config.ssh_user.trim();
    if ssh_user.is_empty() {
        return Err(Error::msg("SSH: user is required"));
    }
    let ssh_port = if config.ssh_port == 0 {
        22
    } else {
        config.ssh_port
    };

    let ssh_config = client::Config {
        inactivity_timeout: Some(Duration::from_secs(300)),
        ..Default::default()
    };
    let mut session = client::connect(Arc::new(ssh_config), (ssh_host, ssh_port), SshHandler)
        .await
        .map_err(|err| ssh_err(format!("SSH: could not reach {ssh_host}:{ssh_port}: {err}")))?;

    authenticate(&mut session, config, ssh_user).await?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|err| Error::msg(format!("SSH: could not bind local forward: {err}")))?;
    let local_addr = listener
        .local_addr()
        .map_err(|err| Error::msg(format!("SSH: local address unavailable: {err}")))?;

    let session = Arc::new(Mutex::new(session));
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
    let session_for_task = Arc::clone(&session);
    let target_host = target_host.to_string();
    let accept_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                accepted = listener.accept() => {
                    let Ok((local, _)) = accepted else { break; };
                    let session = Arc::clone(&session_for_task);
                    let target_host = target_host.clone();
                    tokio::spawn(async move {
                        let _ = forward_one(session, local, &target_host, target_port).await;
                    });
                }
            }
        }
    });

    Ok(SshTunnel {
        local_addr,
        _session: session,
        stop: Some(stop_tx),
        accept_task: Some(accept_task),
    })
}

async fn authenticate(
    session: &mut Handle<SshHandler>,
    config: &ConnectionConfig,
    ssh_user: &str,
) -> Result<()> {
    let ok = match config.ssh_auth {
        SshAuthMethod::Password => {
            if config.ssh_password.is_empty() {
                return Err(Error::msg("SSH: password is required"));
            }
            session
                .authenticate_password(ssh_user, &config.ssh_password)
                .await
                .map_err(|err| ssh_err(format!("SSH: authentication failed: {err}")))?
        }
        SshAuthMethod::PrivateKey => {
            let path = config.ssh_private_key.trim();
            if path.is_empty() {
                return Err(Error::msg("SSH: private key path is required"));
            }
            let key = load_key(path, &config.ssh_passphrase)?;
            session
                .authenticate_publickey(ssh_user, Arc::new(key))
                .await
                .map_err(|err| ssh_err(format!("SSH: authentication failed: {err}")))?
        }
        SshAuthMethod::Agent => authenticate_agent(session, ssh_user).await?,
    };
    if !ok {
        return Err(Error::msg("SSH: authentication failed"));
    }
    Ok(())
}

fn load_key(path: &str, passphrase: &str) -> Result<key::KeyPair> {
    let data = std::fs::read_to_string(path)
        .map_err(|err| Error::msg(format!("SSH: could not read private key: {err}")))?;
    let pass = if passphrase.is_empty() {
        None
    } else {
        Some(passphrase)
    };
    russh_keys::decode_secret_key(&data, pass)
        .map_err(|err| ssh_err(format!("SSH: could not decode private key: {err}")))
}

async fn authenticate_agent(session: &mut Handle<SshHandler>, ssh_user: &str) -> Result<bool> {
    let mut agent = russh_keys::agent::client::AgentClient::connect_env()
        .await
        .map_err(|err| {
            ssh_err(format!(
                "SSH: could not connect to SSH agent (is SSH_AUTH_SOCK set?): {err}"
            ))
        })?;
    let identities = agent
        .request_identities()
        .await
        .map_err(|err| ssh_err(format!("SSH: agent identities failed: {err}")))?;
    if identities.is_empty() {
        return Err(Error::msg("SSH: SSH agent has no identities"));
    }
    for identity in identities {
        let (agent_back, result) = session
            .authenticate_future(ssh_user, identity, agent)
            .await;
        agent = agent_back;
        match result {
            Ok(true) => return Ok(true),
            Ok(false) => continue,
            Err(err) => {
                return Err(ssh_err(format!("SSH: authentication failed: {err}")));
            }
        }
    }
    Ok(false)
}

async fn forward_one(
    session: Arc<Mutex<Handle<SshHandler>>>,
    mut local: TcpStream,
    target_host: &str,
    target_port: u16,
) -> Result<()> {
    let mut channel = {
        let session = session.lock().await;
        session
            .channel_open_direct_tcpip(target_host, target_port as u32, "127.0.0.1", 0)
            .await
            .map_err(|err| {
                ssh_err(format!(
                    "SSH: could not open forward to {target_host}:{target_port}: {err}"
                ))
            })?
    };

    let mut buf = vec![0u8; 32 * 1024];
    loop {
        tokio::select! {
            read = local.read(&mut buf) => {
                let n = read.map_err(|err| Error::msg(format!("SSH: local read: {err}")))?;
                if n == 0 {
                    let _ = channel.eof().await;
                    break;
                }
                channel
                    .data(&buf[..n])
                    .await
                    .map_err(|err| Error::msg(format!("SSH: remote write: {err}")))?;
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { ref data }) => {
                        local
                            .write_all(data)
                            .await
                            .map_err(|err| Error::msg(format!("SSH: local write: {err}")))?;
                    }
                    Some(ChannelMsg::Eof) | None => break,
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn ssh_err(message: impl Into<String>) -> Error {
    Error::msg(message.into())
}

use super::*;
use std::sync::atomic::AtomicU64;
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

type Response = oneshot::Sender<Result<Value>>;
struct Message {
    method: &'static str,
    params: Value,
    send: Response,
}
#[derive(Clone)]
pub struct Host {
    pub pid: u32,
    tx: mpsc::Sender<Message>,
    stop: CancellationToken,
    done: CancellationToken,
    policy: Arc<Policy>,
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn response(line: &str) -> Result<(u64, Result<Value>)> {
    reject_duplicate_keys(line.as_bytes()).map_err(|_| Error::Protocol)?;
    let mut v: Value = serde_json::from_str(line).map_err(|_| Error::Protocol)?;
    let id = v["id"].as_u64().ok_or(Error::Protocol)?;
    if v["jsonrpc"] != "2.0" || v.get("result").is_some() == v.get("error").is_some() {
        return Err(Error::Protocol);
    }
    Ok((
        id,
        match v.get("error") {
            None => Ok(v["result"].take()),
            Some(e) => Err(match e["code"].as_i64() {
                Some(-32001) => Error::Load,
                Some(-32002) => Error::Execution,
                Some(-32003) => Error::InvalidSetting,
                Some(-32004) => Error::ServiceUnavailable,
                Some(-32005) => Error::Cancelled,
                Some(-32006) => Error::Storage,
                Some(-32007) => Error::Limit,
                Some(-32008) => Error::ConfigurationRequired,
                Some(-32009) => Error::InvalidOutput,
                Some(-32010) => Error::RateLimited,
                Some(-32011) => Error::GatewayAuth,
                Some(-32012) => Error::GatewayTimeout,
                _ => return Err(Error::Protocol),
            }),
        },
    ))
}
impl Host {
    pub fn alive(&self) -> bool {
        !self.stop.is_cancelled() && !self.done.is_cancelled()
    }
    pub fn invalidate(&self) {
        self.stop.cancel()
    }
    pub async fn kill(&self) {
        self.stop.cancel();
        self.done.cancelled().await;
    }
    pub async fn shutdown(&self) {
        if self.alive() {
            let _ = timeout(ms(self.policy.reap_ms), self.rpc("shutdown", json!({}))).await;
        }
        self.kill().await;
    }
    async fn rpc(&self, method: &'static str, params: Value) -> Result<Value> {
        let (send, receive) = oneshot::channel();
        self.tx
            .send(Message {
                method,
                params,
                send,
            })
            .await
            .map_err(|_| Error::Host)?;
        receive.await.map_err(|_| Error::Host)?
    }
    pub async fn release(&self, generation: &str, cancel: bool) {
        let method = if cancel { "cancel" } else { "release" };
        if !matches!(
            timeout(
                ms(self.policy.reap_ms + self.policy.cancel_ms),
                self.rpc(method, json!({"generation":generation}))
            )
            .await,
            Ok(Ok(Value::Bool(true)))
        ) {
            self.kill().await
        }
    }
    pub async fn call(
        &self,
        method: &'static str,
        params: Value,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        self.call_until(
            method,
            params,
            cancel,
            tokio::time::Instant::now() + ms(self.policy.timeout_ms),
        )
        .await
    }
    pub async fn call_until(
        &self,
        method: &'static str,
        params: Value,
        cancel: &CancellationToken,
        deadline: tokio::time::Instant,
    ) -> Result<Value> {
        let generation = params["generation"]
            .as_str()
            .ok_or(Error::Protocol)?
            .to_owned();
        let error = tokio::select! {
        biased;
        _=cancel.cancelled()=>Error::Cancelled,
        _=tokio::time::sleep_until(deadline)=>Error::Timeout,
        reply=self.rpc(method,params)=>match reply{
        Err(Error::Load)=>Error::Load,
        v=>return v,
        }
        };
        self.release(&generation, true).await;
        Err(error)
    }
    #[cfg(not(windows))]
    pub async fn start(_: &Path, _: Arc<Policy>, _: &Build, _: Arc<AtomicU64>) -> Result<Self> {
        Err(Error::Unsupported)
    }
    #[cfg(windows)]
    pub async fn start(
        exe: &Path,
        p: Arc<Policy>,
        build: &Build,
        failures: Arc<AtomicU64>,
    ) -> Result<Self> {
        use futures_util::{SinkExt, StreamExt};
        use std::{os::windows::io::AsRawHandle, process::Stdio};
        use tokio::net::windows::named_pipe::ServerOptions;
        use tokio_util::codec::{Framed, LinesCodec};
        use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;
        let work = tempfile::tempdir_in(exe.parent().ok_or(Error::Io)?)?;
        let code = include_bytes!("../host/host.js");
        let file = work.path().join("host.js");
        fs::write(&file, code)?;
        fs::write(
            work.path().join("bunfig.toml"),
            "[install]\nauto = \"disable\"\n",
        )?;
        if fs::read(&file)? != code || !exe.is_absolute() {
            return Err(Error::Integrity);
        }
        let name = format!(r"\\.\pipe\yezi-{}", nonce());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .max_instances(1)
            .reject_remote_clients(true)
            .create(&name)?;
        let mut cmd = tokio::process::Command::new(exe);
        cmd.env_clear()
            .current_dir(work.path())
            .creation_flags(0x08000000)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .args([
                "--no-install",
                "--no-env-file",
                "--config=./bunfig.toml",
                "./host.js",
                &name,
                &p.frame_bytes.to_string(),
                &p.cancel_ms.to_string(),
            ]);
        for key in [
            "SystemRoot",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "HOME",
            "XDG_CONFIG_HOME",
            "APPDATA",
            "LOCALAPPDATA",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        let mut child = cmd.spawn().map_err(|_| Error::Host)?;
        let pid = child.id().ok_or(Error::Host)?;
        let connected = tokio::select! {
        result=timeout(ms(p.handshake_ms),server.connect())=>matches!(result,Ok(Ok(()))),
        _=child.wait()=>false
        };
        let mut peer = 0;
        // Only the child created with this user's token may receive the first frame.
        if !connected
            || unsafe { GetNamedPipeClientProcessId(server.as_raw_handle(), &mut peer) } == 0
            || peer != pid
        {
            let _ = child.kill().await;
            return Err(Error::Host);
        }
        let (tx, mut rx) = mpsc::channel::<Message>(p.queue);
        let stop = CancellationToken::new();
        let done = CancellationToken::new();
        let host = Self {
            pid,
            tx,
            stop: stop.clone(),
            done: done.clone(),
            policy: p.clone(),
        };
        let deadline = ms(p.handshake_ms);
        tokio::spawn(async move {
            let _exit = done.drop_guard();
            let _work = work;
            let mut framed = Framed::new(server, LinesCodec::new_with_max_length(p.frame_bytes));
            let mut seq = 0u64;
            let mut waiting = HashMap::new();
            let mut idle = false;
            loop {
                tokio::select! {
                biased;
                _=stop.cancelled()=>break,
                _=child.wait()=>break,
                line=framed.next()=>{
                let Some(Ok(line))=line else{break};
                let Ok((id,result))=response(&line)else{break};
                let Some(send):Option<Response>=waiting.remove(&id)else{break};
                let _=send.send(result);
                }
                msg=rx.recv()=>{
                let Some(Message{method,params,send})=msg else{break};
                if send.is_closed(){continue}
                seq+=1;
                let line=json!({"jsonrpc":"2.0","id":seq,"method":method,"params":params}).to_string();
                if line.len()>p.frame_bytes{let _=send.send(Err(Error::Limit));continue}
                waiting.insert(seq,send);
                if !matches!(timeout(ms(p.reap_ms),framed.send(line)).await,Ok(Ok(()))){break}
                }
                _=tokio::time::sleep(ms(p.idle_ms)),if waiting.is_empty()=>{idle=true;break}
                }
            }
            if !idle {
                // Fence queued calls before waking any RPC waiter.
                failures.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            }
            stop.cancel();
            let _ = child.start_kill();
            let _ = child.wait().await;
            for (_, send) in waiting {
                let _ = send.send(Err(Error::Host));
            }
        });
        let hello = timeout(deadline, host.rpc("hello", json!({"ipc":IPC}))).await;
        if !matches!(hello,Ok(Ok(ref v)) if v["ipc"]==IPC&&v["version"]==build.version&&v["pid"]==pid)
        {
            host.kill().await;
            return Err(Error::Protocol);
        }
        Ok(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_rejects_logs_and_malformed_responses() {
        for line in [
            r#"LOG {"id":1}"#,
            r#"{"id":1,"result":"ok"}"#,
            r#"{"jsonrpc":"2.0","id":"1","result":true}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32001},"result":false}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":0}}"#,
        ] {
            assert_eq!(response(line), Err(Error::Protocol));
        }
        assert_eq!(
            response(r#"{"jsonrpc":"2.0","id":3,"result":true}"#),
            Ok((3, Ok(json!(true))))
        );
    }
}

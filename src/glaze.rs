use crate::desktop::{Desktop, configured};
use cpui::Waker;
use serde_json::Value;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;
use tungstenite::{Message, WebSocket};

const MONITORS: &str = "query monitors";
const PAUSED: &str = "query paused";
const SUBSCRIBE: &str = "sub -e focus_changed focused_container_moved workspace_activated workspace_deactivated workspace_updated monitor_added monitor_removed monitor_updated window_managed window_unmanaged tiling_direction_changed user_config_changed pause_changed";

pub struct Glaze {
    focus: Sender<String>,
    updates: Receiver<Option<Desktop>>,
    current: Option<Desktop>,
}

impl Glaze {
    pub fn start(waker: Waker) -> Self {
        let (focus, commands) = mpsc::channel();
        let (tx, updates) = mpsc::channel();
        thread::spawn(move || {
            loop {
                if session(&commands, &tx, &waker).is_ok() || tx.send(None).is_err() {
                    break;
                }
                waker.wake();
                // 离线时丢弃旧点击，避免重连后突然切换工作区。
                if let Err(mpsc::RecvTimeoutError::Disconnected) =
                    commands.recv_timeout(Duration::from_secs(3))
                {
                    break;
                }
            }
        });
        Self {
            focus,
            updates,
            current: None,
        }
    }

    pub fn desktop(&mut self) -> Option<&Desktop> {
        for update in self.updates.try_iter() {
            self.current = update;
        }
        self.current.as_ref()
    }

    pub fn focus(&self, name: String) {
        let _ = self.focus.send(name);
    }
}

fn send(socket: &mut WebSocket<TcpStream>, text: &str) -> tungstenite::Result<()> {
    socket.send(Message::text(text))
}

fn focus_command(name: &str) -> String {
    if name.contains(char::is_whitespace) || name.contains(['"', '\\']) {
        format!(
            "command focus --workspace {}",
            serde_json::to_string(name).unwrap()
        )
    } else {
        format!("command focus --workspace {name}")
    }
}

fn session(
    commands: &Receiver<String>,
    updates: &Sender<Option<Desktop>>,
    waker: &Waker,
) -> Result<(), Box<dyn std::error::Error>> {
    let timeout = Some(Duration::from_secs(2));
    let stream =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, 6123).into(), Duration::from_secs(2))?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    stream.set_nodelay(true)?;
    let (mut socket, _) = tungstenite::client("ws://127.0.0.1:6123", stream)?;
    // 仅在后台等待 IPC；读超时让同一个连接也能及时处理点击。
    socket
        .get_mut()
        .set_read_timeout(Some(Duration::from_millis(60)))?;
    let mut config = configured();
    let mut paused = false;
    send(&mut socket, SUBSCRIBE)?;
    send(&mut socket, PAUSED)?;
    send(&mut socket, MONITORS)?;
    let mut pending = true;
    let mut dirty = false;
    loop {
        match commands.try_recv() {
            Ok(name) => send(&mut socket, &focus_command(&name))?,
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty) => {}
        }
        let text = match socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => return Err("GlazeWM disconnected".into()),
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let msg: Value = serde_json::from_str(&text)?;
        let data = &msg["data"];
        if msg["messageType"] == "event_subscription" {
            match data["eventType"].as_str() {
                Some("user_config_changed") => config = configured(),
                Some("pause_changed") => send(&mut socket, PAUSED)?,
                _ => {}
            }
            dirty = true;
        } else {
            let command = msg["clientMessage"].as_str().unwrap_or_default();
            if msg["success"] != true {
                if command.starts_with("command focus ") {
                    eprintln!("GlazeWM 切换失败: {}", msg["error"]);
                    continue;
                }
                return Err("GlazeWM query failed".into());
            }
            match command {
                MONITORS => {
                    pending = false;
                    let desktop = Desktop::from_monitors(data, &config, paused)
                        .ok_or("Invalid monitor data")?;
                    updates.send(Some(desktop))?;
                    waker.wake();
                }
                PAUSED => {
                    let new_value = data.as_bool().unwrap_or(false);
                    dirty |= paused != new_value;
                    paused = new_value;
                }
                SUBSCRIBE => {}
                _ => dirty = true,
            }
        }
        // 一次切换会产生多个事件，最多保留一个在途查询和一次补查。
        if dirty && !pending {
            send(&mut socket, MONITORS)?;
            pending = true;
            dirty = false;
        }
    }
}

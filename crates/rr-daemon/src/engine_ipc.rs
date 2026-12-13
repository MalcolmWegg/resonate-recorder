//! Non-blocking IPC handshake, delta fast-forward, and command dispatch for [`DaemonEngine`].

use rr_timecode::Timecode;

use crate::engine::DaemonEngine;
use crate::error::{DaemonError, Result};
use crate::protocol::{DaemonCommand, IpcEnvelope, IpcMessage, PROTOCOL_VERSION};
use crate::state::UiLinkState;

impl DaemonEngine {
    /// Poll listener/client without blocking audio or disk threads.
    pub(crate) fn pump_ipc(&mut self) -> Result<()> {
        let Some(ref mut ipc) = self.ipc else {
            return Ok(());
        };
        if ipc.poll_accept() {
            let _ = self.state.update(|s| s.ui_link = UiLinkState::Connected);
        }
        if !ipc.has_client() && self.state.snapshot().ui_link != UiLinkState::Disconnected {
            let _ = self.state.update(|s| s.ui_link = UiLinkState::Disconnected);
        }

        let incoming = match self.ipc.as_mut() {
            Some(s) => s.try_recv()?,
            None => None,
        };
        if let Some(env) = incoming {
            self.handle_ipc_envelope(env)?;
        }
        Ok(())
    }

    fn handle_ipc_envelope(&mut self, env: IpcEnvelope) -> Result<()> {
        match env.message {
            IpcMessage::Hello {
                last_seen_delta_seq,
                ..
            } => {
                self.send_ipc(IpcMessage::Welcome {
                    protocol_version: PROTOCOL_VERSION,
                    session_id: self.cfg.session_id.clone(),
                    current_delta_seq: self.state.current_delta_seq(),
                });
                let fast_forward = last_seen_delta_seq.and_then(|s| self.state.deltas_since(s));
                if let Some(deltas) = fast_forward {
                    for d in deltas {
                        self.send_ipc(IpcMessage::StateDelta {
                            delta_seq: d.delta_seq,
                            patch: d.patch,
                        });
                    }
                } else {
                    self.send_ipc(IpcMessage::StateFull {
                        state: Box::new(self.state.snapshot().clone()),
                    });
                }
            }
            IpcMessage::Ping { ts_ms } => {
                self.send_ipc(IpcMessage::Pong { ts_ms });
            }
            IpcMessage::Command { command } => {
                self.handle_command(env.seq_id, command)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_command(&mut self, seq_id: u64, cmd: DaemonCommand) -> Result<()> {
        match cmd {
            DaemonCommand::Record => {
                let tc = Timecode::validated(1, 0, 0, 0, self.cfg.frame_rate).unwrap_or_default();
                self.start_recording(tc)?;
                self.send_ipc(IpcMessage::Ack {
                    ref_seq_id: seq_id,
                    detail: Some("recording started".into()),
                });
            }
            DaemonCommand::Stop => {
                let _ = self.stop_recording()?;
                self.send_ipc(IpcMessage::Ack {
                    ref_seq_id: seq_id,
                    detail: Some("recording stopped".into()),
                });
            }
            DaemonCommand::SplitPart => {
                if let Some(m) = self.mirror.as_ref() {
                    m.request_split();
                }
                self.send_ipc(IpcMessage::Ack {
                    ref_seq_id: seq_id,
                    detail: Some("split requested".into()),
                });
            }
            DaemonCommand::RequestUiClose => match self.state.snapshot().check_ui_close_allowed() {
                Ok(()) => self.send_ipc(IpcMessage::Ack {
                    ref_seq_id: seq_id,
                    detail: Some("safe to close".into()),
                }),
                Err(DaemonError::RecordingActiveGuard(msg)) => self.send_ipc(IpcMessage::Nack {
                    ref_seq_id: seq_id,
                    code: "RECORDING_ACTIVE".into(),
                    reason: msg,
                }),
                Err(e) => self.send_ipc(IpcMessage::Nack {
                    ref_seq_id: seq_id,
                    code: "ERROR".into(),
                    reason: e.to_string(),
                }),
            },
            DaemonCommand::SetSlate {
                scene,
                take,
                roll,
                notes,
            } => {
                if let Some(sc) = scene {
                    self.cfg.scene = sc;
                }
                if let Some(tk) = take {
                    self.cfg.take = tk.max(1);
                }
                if let Some(rl) = roll {
                    self.cfg.roll = rl;
                }
                let _ = self.state.update(|s| {
                    s.scene = self.cfg.scene.clone();
                    s.take = self.cfg.take;
                    s.roll = self.cfg.roll.clone();
                    if let Some(n) = notes {
                        s.notes = n;
                    }
                });
                self.broadcast_latest_delta();
                self.send_ipc(IpcMessage::Ack {
                    ref_seq_id: seq_id,
                    detail: None,
                });
            }
            _ => {
                self.send_ipc(IpcMessage::Ack {
                    ref_seq_id: seq_id,
                    detail: Some("acknowledged".into()),
                });
            }
        }
        Ok(())
    }
}

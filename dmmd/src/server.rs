// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Minimal line-oriented SCPI server: one TCP connection per client, `\n`-terminated commands, one `\n`-terminated
//! answer per query. This is the same shape the DM858 app expects from its hardware daemon, but on the standard
//! instrument port 5025 instead of the Android-local 9999.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::session::Session;

/// Listens forever and serves each connection on its own thread.
pub fn serve(state: Arc<Mutex<Session>>, addr: SocketAddr) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr)?;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&state);
                thread::spawn(move || {
                    if let Err(e) = handle(state, stream) {
                        eprintln!("scpi: connection ended: {e}");
                    }
                });
            }
            Err(e) => eprintln!("scpi: accept failed: {e}"),
        }
    }
    Ok(())
}

fn handle(state: Arc<Mutex<Session>>, stream: TcpStream) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let peer = stream.peer_addr().ok();
    if let Some(peer) = peer {
        eprintln!("scpi: client {peer}");
    }
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let cmd = line.trim_end_matches(['\r', '\n']).trim();
        if cmd.is_empty() {
            continue;
        }
        let answers = {
            let mut session = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            session.execute_line(cmd)
        };
        for answer in answers {
            writeln!(writer, "{answer}")?;
        }
        writer.flush()?;
    }
    if let Some(peer) = peer {
        eprintln!("scpi: client {peer} gone");
    }
    Ok(())
}

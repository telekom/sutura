//-----------------------------------------------------------------------------
// Copyright (c) 2026, Oracle and/or its affiliates.
//
// This software is dual-licensed to you under the Universal Permissive License
// (UPL) 1.0 as shown at https://oss.oracle.com/licenses/upl and Apache License
// 2.0 as shown at http://www.apache.org/licenses/LICENSE-2.0. You may choose
// either license.
//
// If you elect to accept the software under the Apache License, Version 2.0,
// the following applies:
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    https://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//-----------------------------------------------------------------------------

//-----------------------------------------------------------------------------
// transport.rs
//
// Defines the structures and methods used for managing the transport used for
// sending and receiving messages.
//-----------------------------------------------------------------------------

#[cfg(unix)]
use std::os::unix::io::AsRawFd;

#[cfg(windows)]
use std::os::windows::io::AsRawSocket;

use std::cmp::min;
use std::env;
use std::fs;
use std::io::Read;
use std::io::Write;
use std::net::SocketAddr;
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use pkcs8::DecodePrivateKey;
use rustls::ClientConfig as TlsClientConfig;
use rustls::ClientConnection as TlsClientConnection;
use rustls::StreamOwned as TlsStream;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::TrustAnchor;
use rustls::pki_types::pem::PemObject;
use rustls::sign::CertifiedKey;
use zeroize::Zeroize;

use crate::config::Address;
use crate::config::Config;
use crate::constants;
use crate::error::Error;
use crate::error::ErrorKind;
use crate::nne;
use crate::packet::Packet;

enum LowLevelTransport {
    Tcp(TcpStream),
    Tls(Box<TlsStream<TlsClientConnection, TcpStream>>),
}

impl LowLevelTransport {
    /// Checks the operation on the socket, and if it it fails, checks the type
    /// of failure to see if the failure has resulted in a dead connection. In
    /// that case, make sure the socket is marked empty.
    fn check_op<T>(
        socket: &mut Option<Self>,
        operation: impl FnOnce(&mut Self) -> std::io::Result<T>,
    ) -> Result<T, Error> {
        let stream = socket.as_mut().ok_or_else(Error::not_connected)?;
        operation(stream).map_err(|err| {
            let out_err: Error = err.into();
            if matches!(out_err.kind(), ErrorKind::DeadConnection) {
                *socket = None;
            }
            out_err
        })
    }

    /// Flushes all data to the low level transport.
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Tcp(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }

    /// Returns the read timeout associated with the low level transport.
    fn get_read_timeout(&self) -> Result<Option<std::time::Duration>, Error> {
        match self {
            Self::Tcp(s) => Ok(s.read_timeout()?),
            Self::Tls(s) => Ok(s.sock.read_timeout()?),
        }
    }

    /// Neogtiate TLS
    fn negotiate_tls(
        self,
        server_name: &str,
        config: &Config,
    ) -> Result<Self, Error> {
        let mut resolver = CustomClientCertResolver::new(config);
        if let Some(wallet_location) = config.wallet_location() {
            resolver.populate(
                wallet_location,
                config.get_wallet_password_bytes(),
            )?;
        }
        let tls_config = resolver.get_tls_config()?;
        let tls_server_name: rustls::pki_types::ServerName =
            server_name.to_string().try_into().unwrap();
        let conn = rustls::ClientConnection::new(
            Arc::new(tls_config),
            tls_server_name,
        )?;
        let stream = match self {
            Self::Tcp(stream) => stream,
            Self::Tls(orig_stream) => {
                let (_, stream) = orig_stream.into_parts();
                stream
            }
        };
        let tls_stream = rustls::StreamOwned::new(conn, stream);
        Ok(Self::Tls(Box::new(tls_stream)))
    }

    /// Returns the address of the database to which the low level transport is
    /// connected.
    fn peer_addr(&self) -> Result<SocketAddr, Error> {
        match self {
            Self::Tcp(s) => Ok(s.peer_addr()?),
            Self::Tls(s) => Ok(s.sock.peer_addr()?),
        }
    }

    /// Reads bytes from the low level transport and returns the number of
    /// bytes read.
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }

    /// Sets the read and write timeouts for the low level transport.
    fn set_timeout(
        &self,
        duration: Option<std::time::Duration>,
    ) -> Result<(), Error> {
        let stream = match self {
            Self::Tcp(s) => s,
            Self::Tls(s) => &s.sock,
        };
        stream.set_read_timeout(duration)?;
        Ok(stream.set_write_timeout(duration)?)
    }

    /// Shuts down the low-level transport.
    fn shutdown(&mut self) -> Result<(), Error> {
        let stream = match self {
            Self::Tcp(s) => s,
            Self::Tls(s) => {
                s.conn.send_close_notify();
                s.flush()?;
                &mut s.sock
            }
        };
        let _ = stream.shutdown(std::net::Shutdown::Both);
        Ok(())
    }

    /// Writes bytes once so the caller can recheck its deadline between syscalls.
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(s) => s.write(data),
            Self::Tls(s) => s.write(data),
        }
    }
}

pub(crate) struct Transport {
    low_level_transport: Option<LowLevelTransport>,
    socket_num: String,
    max_packet_size: usize,
    read_buf: Vec<u8>,
    available_bytes: usize,
    used_bytes: usize,
    write_buf: Vec<u8>,
    opened_buf: Vec<u8>,
    full_packet_size: bool,
    print_packets: bool,
    op_num: usize,
    native_requested: bool,
    native_deadline: Option<Instant>,
    protection: Option<nne::Protection>,
    /// Set once the native authentication key has been folded in, i.e. once this session has
    /// authenticated. Used only to word an unprotected `DATA` packet's refusal: during
    /// authentication that is the shape a server's own login-failure error takes, so it is named
    /// as a login refusal; afterwards the same bytes are unexplained and named neutrally instead.
    authenticated: bool,
    /// Count of completed `rekey_native_protection_for_reset` calls, for the debug wire
    /// trace only - never a security decision.
    rekey_count: usize,
}

// a custom client certificate resolver is required because the client
// certificates supplied by Oracle Database are v1 certificates and rustls will
// not accept anything less than v3 certificates
#[derive(Debug)]
struct CustomClientCertResolver {
    provider: Arc<CryptoProvider>,
    key: Option<Arc<CertifiedKey>>,
    root_store: Option<rustls::RootCertStore>,
}

// how many bytes should be included for each line of packet output
const BYTES_PER_LINE: usize = 8;

// PEM file header/footers
const PEM_ENCRYPTED_PRIVATE_KEY_HEADER: &str =
    "-----BEGIN ENCRYPTED PRIVATE KEY-----";
const PEM_ENCRYPTED_PRIVATE_KEY_FOOTER: &str =
    "-----END ENCRYPTED PRIVATE KEY-----";
const PEM_UNENCRYPTED_PRIVATE_KEY_HEADER: &str = "-----BEGIN PRIVATE KEY-----";

/// Returns a human-readable name for a TNS packet type, for use in diagnostic
/// messages. Unrecognised types are named by their numeric value.
pub(crate) fn packet_type_label(packet_type: u8) -> String {
    match packet_type {
        constants::PACKET_TYPE_CONNECT => "CONNECT".to_string(),
        constants::PACKET_TYPE_ACCEPT => "ACCEPT".to_string(),
        constants::PACKET_TYPE_REFUSE => "REFUSE".to_string(),
        constants::PACKET_TYPE_REDIRECT => "REDIRECT".to_string(),
        constants::PACKET_TYPE_DATA => "DATA".to_string(),
        constants::PACKET_TYPE_RESEND => "RESEND".to_string(),
        constants::PACKET_TYPE_MARKER => "MARKER".to_string(),
        constants::PACKET_TYPE_CONTROL => "CONTROL".to_string(),
        other => format!("packet type {other}"),
    }
}

/// Diagnostic-only shape check for a DATA record that failed to authenticate:
/// does it look like the server sent a plaintext TTC error message instead of
/// a protected one? This inspects only the still-sealed bytes exactly as they
/// arrived off the wire - the same bytes this transport already holds - never
/// the decrypted plaintext (`Protection::open` never returns that on failure).
/// A record is "plaintext-shaped" when most of it is printable ASCII, which a
/// correctly sealed record practically never is.
fn looks_like_plaintext_ttc_error(record: &[u8]) -> bool {
    if record.is_empty() {
        return false;
    }
    let printable = record
        .iter()
        .filter(|byte| byte.is_ascii_graphic() || **byte == b' ')
        .count();
    printable * 10 >= record.len() * 9
}

/// Returns the character to use for the given byte when displaying packet
/// data.
fn display_char(byte: u8) -> char {
    let ch = byte as char;
    if ch.is_ascii_alphanumeric() || ch.is_ascii_punctuation() {
        ch
    } else {
        '.'
    }
}

/// Returns a string representation of the socket number. Platform specific
/// methods are used for this purpose.
#[cfg(unix)]
fn get_socket_num(stream: &TcpStream) -> String {
    stream.as_raw_fd().to_string()
}

#[cfg(windows)]
fn get_socket_num(stream: &TcpStream) -> String {
    stream.as_raw_socket().to_string()
}

/// Prints packet data in a way convenient for debugging.
fn print_packet(operation: &str, data: &[u8]) {
    let mut hex_values = Vec::<String>::with_capacity(BYTES_PER_LINE);
    let mut display_values = Vec::<char>::with_capacity(BYTES_PER_LINE);
    let mut output_lines = Vec::<String>::new();
    let mut offset: usize = 0;
    output_lines.push(String::from(operation));
    while offset < data.len() {
        hex_values.clear();
        display_values.clear();
        let end_index = min(offset + BYTES_PER_LINE, data.len());
        let line_data = &data[offset..end_index];
        for byte in line_data.iter() {
            hex_values.push(format!("{:02X}", byte));
            display_values.push(display_char(*byte));
        }
        while hex_values.len() < BYTES_PER_LINE {
            hex_values.push(String::from("  "));
            display_values.push(' ');
        }
        let hex_data = hex_values.join(" ");
        let display_data = display_values.iter().collect::<String>();
        let line = format!("{:0>4} : {} |{}|", offset, hex_data, display_data);
        output_lines.push(line);
        offset += BYTES_PER_LINE;
    }
    println!("{}\n", output_lines.join("\n"));
}

impl Transport {
    /// Extracts a packet from the data that has been received from the
    /// database. If insufficient bytes have been read, None is returned which
    /// signals that the caller should wait for some more bytes to be received.
    /// A packet shorter than its header is an error.
    fn extract_packet(&mut self) -> Result<Option<usize>, Error> {
        // insufficient bytes to read the packet size
        if self.available_bytes <= 4 {
            return Ok(None);
        }

        // determine packet size and see if enough bytes are available to read
        // a full packet
        let packet_size = if self.full_packet_size {
            let buf = &self.read_buf[0..4];
            u32::from_be_bytes(buf.try_into().unwrap()) as usize
        } else {
            let buf = &self.read_buf[0..2];
            u16::from_be_bytes(buf.try_into().unwrap()) as usize
        };
        if packet_size < 8 && !self.native_requested {
            return Err(Error::packet_too_short(packet_size));
        }
        if packet_size < 8 || packet_size > self.max_packet_size {
            return Err(Error::native_encryption_refused(
                "invalid packet length",
            ));
        }
        if self.available_bytes < packet_size {
            return Ok(None);
        }

        // all of the bytes are available so return the packet size
        self.used_bytes = packet_size;
        Ok(Some(packet_size))
    }

    /// Checks the packet of the given size at the start of the read buffer
    /// and, on a native-encrypted transport, opens it. Returns whether the
    /// packet to hand out is in `opened_buf` (the header followed by the
    /// plaintext) rather than in the read buffer.
    fn check_and_open_packet(&mut self, size: usize) -> Result<bool, Error> {
        let packet = Packet::new(&self.read_buf[..size])?;
        let packet_type = packet.packet_type();
        if self.protection.is_some()
            && packet_type != constants::PACKET_TYPE_DATA
            && packet_type != constants::PACKET_TYPE_MARKER
        {
            // The protocol's own marker/break packets (TNS break, interrupt and reset
            // acknowledgements) are never encrypted even on a native-encrypted channel,
            // including the break the server sends ahead of an encrypted error reply -
            // so they, and only they, are admitted unprotected here. Anything else
            // arriving without protection (a control packet, a bare ACCEPT, ...) is a
            // genuine integrity gap: name what was expected and what arrived so an
            // operator can tell a protocol gap from a downgrade attempt.
            return Err(Error::native_encryption_refused(format!(
                "expected a protected {} or an unprotected {}, got an unprotected {}",
                packet_type_label(constants::PACKET_TYPE_DATA),
                packet_type_label(constants::PACKET_TYPE_MARKER),
                packet_type_label(packet_type),
            )));
        }
        if packet_type == constants::PACKET_TYPE_DATA {
            if let Some(protection) = self.protection.as_mut() {
                let record = packet.data();
                let record_len = record.len();
                let authenticated = self.authenticated;
                // `open` fails the same way for plaintext, a tampered record, a replay or a
                // lost sequence number - the wording below names only what was observed (an
                // unprotected DATA packet failed to authenticate) plus the likely cause as a
                // hint, never an asserted cause. The decision between the two wordings is this
                // session's own authentication state, not the record's shape: a record's bytes
                // can be forged to look sealed or unsealed either way, but whether this session
                // has completed authentication is this client's own fact.
                let packet_flags = packet.packet_flags();
                let data_flags = packet.data_flags();
                let plaintext_shaped = looks_like_plaintext_ttc_error(record);
                let opened = protection.open(record);
                // Trace only shape/metadata that is already visible on the wire unsealed
                // (lengths and flags) plus the pass/fail outcome - never the sealed or opened
                // bytes themselves and never any key or keystream material.
                log::debug!(
                    "extract_packet: recv DATA, {record_len} byte record, \
                     packet_flags=0x{packet_flags:02x}, data_flags=0x{data_flags:04x}, \
                     open={}",
                    opened.is_ok(),
                );
                let plaintext = opened.map_err(|_| {
                    if authenticated {
                        Error::native_encryption_refused(format!(
                            "expected a protected DATA packet, got one that did not authenticate \
                             ({record_len} byte record, packet_flags=0x{packet_flags:02x}, \
                             data_flags=0x{data_flags:04x}, plaintext_shaped={plaintext_shaped}) \
                             - refused, not read"
                        ))
                    } else {
                        Error::native_encryption_refused(format!(
                            "a DATA packet during login did not authenticate (the shape a server \
                             login refusal takes on native encryption) - refused, not read"
                        ))
                    }
                })?;
                self.opened_buf.clear();
                self.opened_buf.extend_from_slice(
                    &self.read_buf[..Packet::header_size(packet_type)],
                );
                self.opened_buf.extend_from_slice(&plaintext);
                return Ok(true);
            }
        } else if self.protection.is_some() {
            log::debug!(
                "extract_packet: recv {} ({} byte record)",
                packet_type_label(packet_type),
                packet.data().len(),
            );
        }
        Ok(false)
    }

    /// Returns the op header used when displaying packet data.
    fn get_op_header(&self, op: &str) -> String {
        let formatted_date =
            jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S%.6f");

        format!(
            "{} {} [op {}] on socket {}",
            formatted_date, op, self.op_num, self.socket_num
        )
    }

    /// Attempts to read a packet from the stream, if it is connected. The
    /// number of bytes read is returned.
    fn read_packet(&mut self) -> Result<(), Error> {
        if let Some(deadline) = self.native_deadline {
            self.negotiation_deadline(deadline)?;
        }
        let buf = &mut self.read_buf[self.available_bytes..];
        let num_bytes =
            LowLevelTransport::check_op(&mut self.low_level_transport, |t| {
                t.read(buf)
            })?;
        if num_bytes == 0 {
            self.low_level_transport = None;
            Err(Error::dead_connection())
        } else {
            self.available_bytes += num_bytes;
            Ok(())
        }
    }

    /// Writes a packet to the stream, if the stream is currently connected.
    fn write_packet(&mut self) -> Result<(), Error> {
        if self.print_packets {
            self.op_num += 1;
            let header = self.get_op_header("Sending packet");
            print_packet(&header, &self.write_buf);
        }
        let mut offset = 0;
        while offset < self.write_buf.len() {
            if let Some(deadline) = self.native_deadline {
                self.negotiation_deadline(deadline)?;
            }
            let data = &self.write_buf[offset..];
            let written =
                LowLevelTransport::check_op(&mut self.low_level_transport, |t| {
                    loop {
                        match t.write(data) {
                            Err(error)
                                if error.kind()
                                    == std::io::ErrorKind::Interrupted => {}
                            result => return result,
                        }
                    }
                })?;
            if written == 0 {
                return Err(Error::dead_connection());
            }
            offset += written;
        }
        Ok(())
    }

    /// Closes the TCP connection to the database.
    pub(crate) fn close(&mut self) -> Result<(), Error> {
        self.protection = None;
        self.native_deadline = None;
        if self.native_requested {
            self.read_buf.zeroize();
            self.write_buf.zeroize();
            self.opened_buf.zeroize();
            self.available_bytes = 0;
            self.used_bytes = 0;
        }
        if self.print_packets {
            self.op_num += 1;
            let header = self.get_op_header("Disconnecting transport");
            println!("{}\n", header);
        }
        self.low_level_transport
            .take()
            .ok_or_else(Error::not_connected)
            .and_then(|mut t| t.shutdown())
    }

    /// Establishes a TCP connection to the database.
    pub(crate) fn connect(
        &mut self,
        stream: TcpStream,
        address: &Address,
        config: &Config,
    ) -> Result<(), Error> {
        if config.native_encryption() && address.protocol() != "tcp" {
            return Err(Error::native_encryption_refused(
                "native mode requires TCP",
            ));
        }
        self.protection = None;
        self.native_requested = config.native_encryption();
        if self.native_requested {
            self.print_packets = false;
        }
        stream.set_nodelay(true)?;
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(None)?;
        self.socket_num = get_socket_num(&stream);
        self.low_level_transport = Some(LowLevelTransport::Tcp(stream));
        if address.protocol() == "tcps" {
            self.negotiate_tls(address.host(), config)?;
        }
        Ok(())
    }

    /// Returns the read timeout associated with the transport.
    pub(crate) fn get_read_timeout(
        &self,
    ) -> Result<Option<std::time::Duration>, Error> {
        self.low_level_transport
            .as_ref()
            .ok_or_else(Error::not_connected)
            .and_then(|t| t.get_read_timeout())
    }

    /// Establishes protection before the first TTC or authentication message.
    pub(crate) fn negotiate_native(
        &mut self,
        timeout: Option<Duration>,
    ) -> Result<(), Error> {
        let deadline =
            Instant::now() + timeout.unwrap_or(Duration::from_secs(30));
        self.native_deadline = Some(deadline);
        let result = self
            .negotiate_native_inner(deadline)
            .and_then(|()| self.set_timeout(None));
        self.native_deadline = None;
        if result.is_err() {
            let _ = self.close();
        }
        result
    }

    fn negotiation_deadline(&self, deadline: Instant) -> Result<(), Error> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| {
                Error::native_encryption_refused(
                    "negotiation deadline exceeded",
                )
            })?;
        self.set_timeout(Some(remaining))
    }

    fn negotiate_native_inner(
        &mut self,
        deadline: Instant,
    ) -> Result<(), Error> {
        self.negotiation_deadline(deadline)?;
        self.send_packets(constants::PACKET_TYPE_DATA, 0, 0, &nne::offer())?;
        let mut data = Vec::new();
        loop {
            self.negotiation_deadline(deadline)?;
            let packet = self.receive_packet()?;
            let record = packet.data();
            if packet.packet_type() != constants::PACKET_TYPE_DATA
                || packet.data_flags() != 0
                || record.is_empty()
                || record.len() > nne::MAX_NEGOTIATION - data.len()
            {
                return Err(Error::native_encryption_refused(
                    "invalid negotiation packet",
                ));
            }
            data.extend_from_slice(record);
            if data.len() >= 6 {
                let length = nne::frame_length(&data)?;
                if data.len() > length {
                    return Err(Error::native_encryption_refused(
                        "negotiation length mismatch",
                    ));
                }
                if data.len() == length {
                    break;
                }
            }
        }
        let (response, protection) = nne::establish(&data)?;
        self.negotiation_deadline(deadline)?;
        self.send_packets(constants::PACKET_TYPE_DATA, 0, 0, &response)?;
        self.protection = Some(protection);
        Ok(())
    }

    pub(crate) fn fold_native_key(&mut self, key: &[u8]) -> Result<(), Error> {
        if let Some(protection) = self.protection.as_mut() {
            if let Err(error) = protection.fold(key) {
                let _ = self.close();
                return Err(error);
            }
            self.authenticated = true;
        }
        Ok(())
    }

    pub(crate) fn uses_native(&self) -> bool {
        self.protection.is_some()
    }

    /// Re-derives the native MAC keystreams for a break/reset, a no-op without
    /// native encryption. Must be called once the client has sent its own reset
    /// marker, matching what the server independently does at the same point;
    /// see `nne::record::HashState::rekey_for_reset`.
    pub(crate) fn rekey_native_protection_for_reset(
        &mut self,
    ) -> Result<(), Error> {
        match self.protection.as_mut() {
            Some(protection) => {
                protection.rekey_for_reset()?;
                self.rekey_count += 1;
                log::debug!(
                    "rekey_native_protection_for_reset: rekey_count={}",
                    self.rekey_count
                );
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Count of completed resets' rekeys so far, for the debug wire trace only.
    pub(crate) fn rekey_count(&self) -> usize {
        self.rekey_count
    }

    /// Builds a connected, loopback-backed native transport for tests outside
    /// this module that need a real `Client` to drive the reset handshake
    /// without a live database. With `protected`, the client side carries the
    /// same symmetric protection a completed native negotiation would have
    /// installed, so a `DATA` packet the test writes through the matching
    /// peer protection (`nne::protection_for_test_peer`) is read back
    /// decrypted exactly as production code sees it.
    #[cfg(test)]
    pub(crate) fn native_pair_for_test(
        max_packet_size: usize,
        protected: bool,
    ) -> (TcpStream, Self) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client =
            TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let mut transport = Self::new();
        transport.low_level_transport = Some(LowLevelTransport::Tcp(client));
        transport.native_requested = true;
        transport.set_max_packet_size(max_packet_size);
        transport.set_full_packet_size();
        transport.set_timeout(Some(Duration::from_secs(2))).unwrap();
        if protected {
            transport.protection = Some(nne::protection_for_test());
        }
        (server, transport)
    }

    /// Negotiates TLS on the connection.
    pub(crate) fn negotiate_tls(
        &mut self,
        server_name: &str,
        config: &Config,
    ) -> Result<(), Error> {
        if self.native_requested {
            return Err(Error::native_encryption_refused(
                "native mode cannot renegotiate TLS",
            ));
        }
        if self.print_packets {
            self.op_num += 1;
            let header = self.get_op_header("Negotiate TLS");
            println!("{}\n", header);
        }
        let low_level_transport = self.low_level_transport.take().unwrap();
        self.low_level_transport =
            Some(low_level_transport.negotiate_tls(server_name, config)?);
        Ok(())
    }

    /// Creates a new empty transport.
    pub(crate) fn new() -> Self {
        Self {
            low_level_transport: None,
            socket_num: String::new(),
            max_packet_size: 0,
            read_buf: Vec::new(),
            available_bytes: 0,
            used_bytes: 0,
            write_buf: Vec::new(),
            opened_buf: Vec::new(),
            full_packet_size: false,
            print_packets: env::var_os("RSO_DEBUG_PACKETS").is_some(),
            op_num: 0,
            native_requested: false,
            native_deadline: None,
            protection: None,
            authenticated: false,
            rekey_count: 0,
        }
    }

    /// Returns the address of the database to which the transport is
    /// connected.
    pub(crate) fn peer_addr(&self) -> Result<SocketAddr, Error> {
        self.low_level_transport
            .as_ref()
            .ok_or_else(Error::not_connected)
            .and_then(|t| t.peer_addr())
    }

    /// Reads data from the database and returns a single packet, or an error
    /// indicating that the connection is no longer valid.
    pub(crate) fn receive_packet(&mut self) -> Result<Packet<'_>, Error> {
        let opened = match self.receive_packet_inner() {
            Ok(opened) => opened,
            Err(err) => {
                if self.native_requested {
                    let _ = self.close();
                }
                return Err(err);
            }
        };
        Packet::new(if opened {
            &self.opened_buf[..]
        } else {
            &self.read_buf[..self.used_bytes]
        })
    }

    /// Reads from the database until a full packet is available, checks it
    /// and, when the transport is native-encrypted, opens it. Returns
    /// whether the packet to hand out is in `opened_buf`.
    fn receive_packet_inner(&mut self) -> Result<bool, Error> {
        if self.available_bytes > 0 && self.used_bytes > 0 {
            if self.available_bytes > self.used_bytes {
                self.read_buf
                    .copy_within(self.used_bytes..self.available_bytes, 0);

                self.available_bytes -= self.used_bytes;
                self.used_bytes = 0;
            } else {
                self.available_bytes = 0;
            }
            self.used_bytes = 0;
        }
        loop {
            if let Some(packet_size) = self.extract_packet()? {
                if self.print_packets {
                    self.op_num += 1;
                    let header = self.get_op_header("Receiving packet");
                    print_packet(&header, &self.read_buf[0..packet_size]);
                }
                return self.check_and_open_packet(packet_size);
            }
            self.read_packet()?;
        }
    }

    pub(crate) fn send_packets(
        &mut self,
        packet_type: u8,
        packet_flags: u8,
        data_flags: u16,
        data: &[u8],
    ) -> Result<(), Error> {
        let result = self.send_packets_inner(
            packet_type,
            packet_flags,
            data_flags,
            data,
        );
        if result.is_err() && self.native_requested {
            let _ = self.close();
        }
        result
    }

    fn send_packets_inner(
        &mut self,
        packet_type: u8,
        packet_flags: u8,
        data_flags: u16,
        mut data: &[u8],
    ) -> Result<(), Error> {
        let header_size = Packet::header_size(packet_type);
        let overhead = if packet_type == constants::PACKET_TYPE_DATA {
            self.protection.as_ref().map_or(0, nne::Protection::overhead)
        } else {
            0
        };
        let max_data_size = self
            .max_packet_size
            .checked_sub(header_size + overhead)
            .filter(|&n| n > 0)
            .ok_or_else(|| {
                Error::native_encryption_refused(
                    "packet size cannot hold protection",
                )
            })?;
        loop {
            let packet_data_size = min(max_data_size, data.len());
            let packet_data = &data[..packet_data_size];
            data = &data[packet_data_size..];
            let protected;
            let packet_data = if packet_type == constants::PACKET_TYPE_DATA {
                if let Some(protection) = self.protection.as_mut() {
                    protected = protection.seal(packet_data)?;
                    protected.as_slice()
                } else {
                    packet_data
                }
            } else {
                packet_data
            };
            let packet_size = packet_data.len() + header_size;
            self.write_buf.clear();
            if self.full_packet_size {
                let value: u32 = packet_size.try_into().unwrap();
                self.write_buf.extend(value.to_be_bytes());
            } else {
                let value: u16 = packet_size.try_into().unwrap();
                self.write_buf.extend(value.to_be_bytes());
                self.write_buf.push(0);
                self.write_buf.push(0);
            }
            self.write_buf.push(packet_type);
            self.write_buf.push(packet_flags);
            self.write_buf.push(0);
            self.write_buf.push(0);
            if packet_type == constants::PACKET_TYPE_DATA {
                self.write_buf.extend(data_flags.to_be_bytes());
            }
            self.write_buf.extend(packet_data);
            self.write_packet()?;
            if data.is_empty() {
                break;
            }
        }
        LowLevelTransport::check_op(
            &mut self.low_level_transport,
            LowLevelTransport::flush,
        )
    }

    /// Sets the maximum packet size for the transport since it may vary for
    /// each description that is specified in the connect string.
    pub(crate) fn set_max_packet_size(&mut self, size: usize) {
        self.read_buf.resize(size, 0);
        self.write_buf.clear();
        self.write_buf.reserve_exact(size);
        self.max_packet_size = size;
    }

    /// Sets the read and write timeouts for the transport.
    pub(crate) fn set_timeout(
        &self,
        duration: Option<std::time::Duration>,
    ) -> Result<(), Error> {
        self.low_level_transport
            .as_ref()
            .ok_or_else(Error::not_connected)
            .and_then(|t| t.set_timeout(duration))
    }

    /// Indicates that the full packet size should be used for all subsequent
    /// packets sent on the transport.
    pub(crate) fn set_full_packet_size(&mut self) {
        self.full_packet_size = true;
    }

    /// Returns whether this transport is currently wrapped in TLS.
    pub(crate) fn uses_tls(&self) -> bool {
        matches!(self.low_level_transport, Some(LowLevelTransport::Tls(_)))
    }
}

impl CustomClientCertResolver {
    /// Creates a new structure and returns it. The certificate roots are the
    /// trust anchors in the configuration, if any, and otherwise the public
    /// certificate roots.
    fn new(config: &Config) -> Self {
        let roots = match config.trust_anchors() {
            Some(anchors) => anchors.to_vec(),
            None => webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        Self {
            provider: CryptoProvider::get_default().cloned().unwrap_or_else(
                || Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
            ),
            key: None,
            root_store: Some(rustls::RootCertStore { roots }),
        }
    }

    /// Returns the TLS configuration to use when connecting to the database.
    fn get_tls_config(mut self) -> Result<TlsClientConfig, Error> {
        let root_store = self.root_store.take().unwrap();
        Ok(TlsClientConfig::builder_with_provider(self.provider.clone())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(root_store)
            .with_client_cert_resolver(Arc::new(self)))
    }

    /// Populates the certified key with the contents of the wallet defined in
    /// the configuration, if one was defined. If the wallet does not contain a
    /// private key, then the certificates that are contained in the wallet are
    /// returned directly and used as part of the certificate roots used to
    /// validate the server certificate instead.
    fn populate(
        &mut self,
        wallet_location: &str,
        wallet_password: Vec<u8>,
    ) -> Result<(), Error> {
        let file_name = Path::new(wallet_location).join("ewallet.pem");
        let contents = fs::read_to_string(&file_name).map_err(|e| {
            Error::wallet_missing(e, file_name.display().to_string())
        })?;

        // retrieve any certificates
        let mut certs: Vec<CertificateDer> = Vec::new();
        for result in CertificateDer::pem_slice_iter(contents.as_bytes()) {
            certs.push(result?);
        }

        // if an encrypted private key is found, the pkcs8 crate is
        // required to decrypt it using the wallet password
        let mut private_key: Option<PrivateKeyDer> = None;
        if let Some(start_pos) =
            contents.find(PEM_ENCRYPTED_PRIVATE_KEY_HEADER)
            && let Some(end_pos) =
                contents.find(PEM_ENCRYPTED_PRIVATE_KEY_FOOTER)
        {
            let part = &contents
                [start_pos..end_pos + PEM_ENCRYPTED_PRIVATE_KEY_FOOTER.len()];
            let (_label, doc) = pkcs8::SecretDocument::from_pem(part)
                .map_err(|e| {
                    Error::wallet_private_key_invalid(e.to_string())
                })?;
            let decrypted_key =
                pkcs8::SecretDocument::from_pkcs8_encrypted_der(
                    doc.as_bytes(),
                    wallet_password,
                )
                .map_err(|e| {
                    Error::wallet_password_missing_or_invalid(
                        file_name.display().to_string(),
                        e.to_string(),
                    )
                })?;
            private_key = Some(PrivateKeyDer::Pkcs8(
                decrypted_key.as_bytes().to_vec().into(),
            ));

        // for the unencrypted private key, the rustls crate can be used
        } else if contents.contains(PEM_UNENCRYPTED_PRIVATE_KEY_HEADER) {
            private_key = Some(
                PrivateKeyDer::from_pem_slice(contents.as_bytes()).map_err(
                    |e| Error::wallet_private_key_invalid(e.to_string()),
                )?,
            );
        }

        // if a private key was found, setup the certified key to pass to the
        // server
        if let Some(key) = private_key {
            let signing_key =
                self.provider.key_provider.load_private_key(key)?;
            self.key =
                Some(Arc::new(CertifiedKey::new(certs.clone(), signing_key)));
        }

        // add any certificates found in the file to the root store
        let root_store: &mut rustls::RootCertStore =
            self.root_store.as_mut().unwrap();
        for cert in certs.into_iter() {
            root_store.add(cert)?;
        }

        Ok(())
    }
}

impl rustls::client::ResolvesClientCert for CustomClientCertResolver {
    fn resolve(
        &self,
        _acceptable_issuers: &[&[u8]],
        _sigschemes: &[rustls::SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        self.key.clone()
    }

    fn has_certs(&self) -> bool {
        self.key.is_some()
    }
}

/// Parses the PEM encoded certificates and returns the trust anchors they
/// define. An error is returned if there are no certificates or if one of them
/// cannot be used as a trust anchor.
pub(crate) fn parse_trust_anchors(
    pem: &str,
) -> Result<Vec<TrustAnchor<'static>>, Error> {
    let mut root_store = rustls::RootCertStore::empty();
    for result in CertificateDer::pem_slice_iter(pem.as_bytes()) {
        let cert =
            result.map_err(|e| Error::invalid_trust_anchors(e.to_string()))?;
        root_store
            .add(cert)
            .map_err(|e| Error::invalid_trust_anchors(e.to_string()))?;
    }
    if root_store.is_empty() {
        return Err(Error::invalid_trust_anchors(
            "no certificates found".to_string(),
        ));
    }
    Ok(root_store.roots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::crypto::CryptoProvider;

    const CA_PEM: &str = include_str!("../tests/data/ca.pem");

    #[test]
    fn tls_uses_aws_lc_fallback_without_installing_a_provider() {
        assert!(CryptoProvider::get_default().is_none());
        let tls = CustomClientCertResolver::new(&Config::default())
            .get_tls_config()
            .unwrap();
        let aws_lc = rustls::crypto::aws_lc_rs::default_provider();
        let groups = |provider: &CryptoProvider| {
            provider
                .kx_groups
                .iter()
                .map(|group| group.name())
                .collect::<Vec<_>>()
        };
        assert_eq!(groups(tls.crypto_provider()), groups(&aws_lc));
        assert!(CryptoProvider::get_default().is_none());
    }

    #[test]
    fn tls_preserves_an_installed_provider_and_its_resolver_snapshot() {
        // Isolate the irreversible process-wide installation from other cells.
        if std::env::var_os("ORACLE_PROVIDER_TEST_CHILD").is_none() {
            let child = std::process::Command::new(
                std::env::current_exe().unwrap(),
            )
            .args([
                "--exact",
                "transport::tests::tls_preserves_an_installed_provider_and_its_resolver_snapshot",
                "--nocapture",
            ])
            .env("ORACLE_PROVIDER_TEST_CHILD", "1")
            .output().unwrap();
            assert!(
                child.status.success(),
                "{}{}",
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            );
            return;
        }
        assert!(CryptoProvider::get_default().is_none());
        let before_install = CustomClientCertResolver::new(&Config::default());
        CryptoProvider {
            cipher_suites: vec![
                rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256,
            ],
            ..rustls::crypto::aws_lc_rs::default_provider()
        }.install_default().unwrap();
        let installed = CryptoProvider::get_default().unwrap();
        let captured = before_install.get_tls_config().unwrap();
        assert!(!Arc::ptr_eq(captured.crypto_provider(), installed));
        let tls = CustomClientCertResolver::new(&Config::default())
            .get_tls_config()
            .unwrap();
        assert!(Arc::ptr_eq(tls.crypto_provider(), installed));
    }

    #[test]
    fn public_roots_are_used_without_trust_anchors() {
        let resolver = CustomClientCertResolver::new(&Config::default());
        let root_store = resolver.root_store.unwrap();
        assert_eq!(
            root_store.roots.len(),
            webpki_roots::TLS_SERVER_ROOTS.len()
        );
    }

    #[test]
    fn trust_anchors_replace_the_public_roots() {
        let config = Config::default().set_trust_anchors_pem(CA_PEM).unwrap();
        let resolver = CustomClientCertResolver::new(&config);
        let root_store = resolver.root_store.unwrap();
        assert_eq!(root_store.roots.len(), 1);
    }
}

#[cfg(test)]
#[path = "nne/transport_tests.rs"]
mod native_tests;

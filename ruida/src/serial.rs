//! USB serial transport.
//!
//! The 644x controller's USB port is an FTDI chip (VID 0403, PID 6001).
//! It shows up as a COM port on Windows (if the FTDI "VCP" driver is loaded),
//! /dev/cu.usbserial-* on macOS and /dev/ttyUSB* on Linux.
//! Settings follow MeerK40t: 115200 8N1, RTS/CTS flow control, DTR on.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use serialport::{ClearBuffer, FlowControl, SerialPort, SerialPortType};

use crate::link::Transport;

pub const FTDI_VID: u16 = 0x0403;
pub const FTDI_PID: u16 = 0x6001;
pub const BAUD: u32 = 115_200;
/// How long a command may wait for the controller to take it before we give
/// up. (Job data waits as long as it takes, see `write_while`.)
const PATIENCE: Duration = Duration::from_secs(2);
/// Bytes written at once: always fits a system buffer that is nearly empty,
/// and lasts for 20 ms at our speed.
const PIECE: usize = 256;
/// How often to look whether everything has gone out.
const DRAIN_POLL: Duration = Duration::from_millis(2);
/// How often `go_on` is asked while data is held back.
const ASK_EVERY: Duration = Duration::from_millis(50);

pub struct PortInfo {
    pub name: String,
    pub description: String,
    pub looks_like_ruida: bool,
}

pub fn list_ports() -> Result<Vec<PortInfo>, serialport::Error> {
    let mut ports: Vec<PortInfo> = serialport::available_ports()?
        .into_iter()
        // macOS lists every device twice; the tty.* twin blocks on open.
        .filter(|p| !p.port_name.starts_with("/dev/tty."))
        .map(|p| match p.port_type {
            SerialPortType::UsbPort(u) => PortInfo {
                description: format!(
                    "USB {:04x}:{:04x} {} {}",
                    u.vid,
                    u.pid,
                    u.manufacturer.unwrap_or_default(),
                    u.product.unwrap_or_default()
                )
                .trim_end()
                .to_string(),
                looks_like_ruida: u.vid == FTDI_VID && u.pid == FTDI_PID,
                name: p.port_name,
            },
            other => PortInfo { name: p.port_name, description: format!("{other:?}"), looks_like_ruida: false },
        })
        .collect();
    ports.sort_by_key(|p| !p.looks_like_ruida);
    Ok(ports)
}

pub struct SerialTransport {
    port: Box<dyn SerialPort>,
}

impl SerialTransport {
    pub fn open(name: &str, hardware_flow_control: bool) -> Result<Self, serialport::Error> {
        let flow = if hardware_flow_control { FlowControl::Hardware } else { FlowControl::None };
        let mut port = serialport::new(name, BAUD).flow_control(flow).timeout(Duration::from_millis(50)).open()?;
        port.write_data_terminal_ready(true)?;
        Ok(SerialTransport { port })
    }

    /// Write `data` and wait until it has gone out, for as long as `go_on`
    /// says so. Returns false if it said no.
    ///
    /// The system's own waiting has no time limit: `flush` hangs while the
    /// controller holds data back, and so does a write of more than fits. So
    /// only small pieces are written, each once the one before is nearly out.
    fn push(&mut self, data: &[u8], go_on: &mut dyn FnMut() -> bool) -> io::Result<bool> {
        for mut piece in data.chunks(PIECE) {
            if !self.wait_until_left(PIECE as u32, go_on) {
                return Ok(false);
            }
            while !piece.is_empty() {
                match self.port.write(piece) {
                    // Nothing taken within the port's short timeout: Windows says 0, others TimedOut.
                    Ok(0) => {}
                    Ok(n) => {
                        piece = &piece[n..];
                        continue;
                    }
                    Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(e) => return Err(e),
                }
                if !go_on() {
                    return Ok(false);
                }
            }
        }
        Ok(self.wait_until_left(0, go_on))
    }

    /// Wait until at most `bytes` are still to go out; false if `go_on` said no.
    fn wait_until_left(&self, bytes: u32, go_on: &mut dyn FnMut() -> bool) -> bool {
        let mut asked = Instant::now();
        // A driver that can't tell counts as done.
        while self.port.bytes_to_write().is_ok_and(|n| n > bytes) {
            if asked.elapsed() >= ASK_EVERY {
                if !go_on() {
                    return false;
                }
                asked = Instant::now();
            }
            std::thread::sleep(DRAIN_POLL);
        }
        true
    }
}

/// Closing must not wait for data the controller doesn't take.
impl Drop for SerialTransport {
    fn drop(&mut self) {
        let _ = self.port.clear(ClearBuffer::Output);
    }
}

impl Transport for SerialTransport {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        let deadline = Instant::now() + PATIENCE;
        if self.push(data, &mut || Instant::now() < deadline)? {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::TimedOut, "the controller stopped accepting data"))
        }
    }

    fn write_while(&mut self, data: &[u8], go_on: &mut dyn FnMut() -> bool) -> io::Result<bool> {
        self.push(data, go_on)
    }

    fn write_urgent(&mut self, data: &[u8]) -> io::Result<()> {
        self.port.clear(ClearBuffer::Output).map_err(io::Error::from)?;
        self.write_all(data)
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.port.read(buf)
    }

    fn clear_input(&mut self) -> io::Result<()> {
        self.port.clear(ClearBuffer::Input).map_err(io::Error::from)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serialport::TTYPort;

    /// A pseudo-terminal nobody reads: it soon takes no more data, like a
    /// paused controller. Waiting for it must end when we say so.
    #[test]
    fn held_back_data_can_be_given_up_on() {
        let (mut far, mut near) = TTYPort::pair().unwrap();
        near.set_timeout(Duration::from_millis(20)).unwrap();
        far.set_timeout(Duration::from_millis(20)).unwrap();
        let mut t = SerialTransport { port: Box::new(near) };
        let started = Instant::now();
        let mut asked = 0;
        let done = t.write_while(&vec![0x55; 1_000_000], &mut || {
            asked += 1;
            asked < 3
        });
        assert!(!done.unwrap() && asked == 3);
        assert!(t.write_all(&vec![0x55; 100_000]).is_err(), "a command gives up by itself");
        assert!(started.elapsed() < Duration::from_secs(10));

        // Read on the other side, it all goes through.
        let reader = std::thread::spawn(move || {
            let (mut buf, mut last) = ([0u8; 4096], Instant::now());
            while last.elapsed() < Duration::from_millis(500) {
                if far.read(&mut buf).is_ok_and(|n| n > 0) {
                    last = Instant::now();
                }
            }
        });
        assert!(t.write_while(&vec![0x55; 50_000], &mut || true).unwrap());
        reader.join().unwrap();
    }
}

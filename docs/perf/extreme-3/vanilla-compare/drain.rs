//! A player that stands still and reads as fast as it can: `drain PORT NAME VIEW`.
//! Only small packets matter here, and those are never compressed, so it needs no zlib.
use std::io::{Read, Write};
use std::net::TcpStream;

fn varint(mut v: u32, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(data: &[u8]) -> Option<(u32, usize)> {
    let mut value = 0;
    for (i, byte) in data.iter().enumerate().take(5) {
        value |= u32::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

fn string(text: &str, out: &mut Vec<u8>) {
    varint(text.len() as u32, out);
    out.extend(text.as_bytes());
}

fn send(stream: &mut TcpStream, compressed: bool, id: u8, body: &[u8]) {
    let mut out = Vec::new();
    varint((body.len() + 1 + usize::from(compressed)) as u32, &mut out);
    if compressed {
        out.push(0);
    }
    out.push(id);
    out.extend(body);
    stream.write_all(&out).expect("write");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = args[1].parse().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream.set_nodelay(true).unwrap();
    let mut body = Vec::new();
    varint(777, &mut body);
    string("localhost", &mut body);
    body.extend(port.to_be_bytes());
    body.push(2);
    send(&mut stream, false, 0, &body);
    let mut body = Vec::new();
    string(&args[2], &mut body);
    let mut id = [7u8; 16];
    for (to, from) in id.iter_mut().zip(args[2].bytes()) {
        *to = from;
    }
    body.extend(id);
    send(&mut stream, false, 0, &body);
    let (mut state, mut packed) = (0, false);
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 1 << 20];
    loop {
        let n = stream.read(&mut chunk).expect("read");
        if n == 0 {
            println!("closed");
            std::process::exit(1);
        }
        buffer.extend(&chunk[..n]);
        let mut at = 0;
        while let Some((size, used)) = read_varint(&buffer[at..]) {
            let (from, to) = (at + used, at + used + size as usize);
            if to > buffer.len() {
                break;
            }
            at = to;
            let mut data = &buffer[from..to];
            if packed {
                if data[0] != 0 {
                    continue;
                }
                data = &data[1..];
            }
            let Some((packet, used)) = read_varint(data) else { continue };
            let data = data[used..].to_vec();
            match (state, packet) {
                (0, 3) => packed = true,
                (0, 2) => {
                    send(&mut stream, packed, 3, &[]);
                    let mut body = Vec::new();
                    string("en_us", &mut body);
                    body.extend([args[3].parse().unwrap(), 0, 1, 0x7f, 1, 0, 1, 0]);
                    send(&mut stream, packed, 0, &body);
                    state = 1;
                }
                (1, 15) => send(&mut stream, packed, 7, &data),
                (1, 4) => send(&mut stream, packed, 4, &data),
                (1, 3) => {
                    send(&mut stream, packed, 3, &[]);
                    state = 2;
                    println!("play");
                }
                (2, 45) => send(&mut stream, packed, 28, &data),
                (2, 11) => send(&mut stream, packed, 11, &64f32.to_be_bytes()),
                (2, 73) => {
                    let (_, used) = read_varint(&data).unwrap();
                    let mut body = data[..used + 24].to_vec();
                    body.extend(&data[used + 48..used + 56]);
                    send(&mut stream, packed, 0, &body);
                }
                _ => {}
            }
        }
        buffer.drain(..at);
    }
}

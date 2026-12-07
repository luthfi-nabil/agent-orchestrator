//! M8-B00 spike: (1) keyring across processes, (2) tiny_http on 127.0.0.1 only, (3) child exit code
//! and stdio pass-through. Run: cargo run -p am-engine --example m8_spike
use std::process::Command;

fn entry() -> keyring::Entry {
    keyring::Entry::new("AgentMonitorSpike", "secret/SPIKE_TEST").unwrap()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("set") => {
            entry().set_password("spike-value-12345").unwrap();
            return;
        }
        Some("get") => {
            print!("{}", entry().get_password().unwrap());
            return;
        }
        Some("del") => {
            entry().delete_credential().unwrap();
            return;
        }
        Some("exit7") => {
            println!("child-out");
            eprintln!("child-err");
            std::process::exit(7);
        }
        _ => {}
    }
    let me = std::env::current_exe().unwrap();
    // 1. keyring: written by a child process, read by another, deleted, then gone.
    assert!(Command::new(&me).arg("set").status().unwrap().success());
    let out = Command::new(&me).arg("get").output().unwrap();
    println!(
        "1 keyring read by other process: {:?}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "spike-value-12345");
    assert!(Command::new(&me).arg("del").status().unwrap().success());
    println!(
        "1 after delete get_password -> {:?}",
        entry().get_password().is_err()
    );
    // 2. tiny_http on loopback only.
    let srv = tiny_http::Server::http("127.0.0.1:43919").unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel::<String>(8);
    let h = std::thread::spawn(move || {
        for _ in 0..1 {
            let mut rq = srv.recv().unwrap();
            let mut b = String::new();
            rq.as_reader().read_to_string(&mut b).unwrap();
            tx.send(format!("{} {} body={}", rq.method(), rq.url(), b))
                .unwrap();
            rq.respond(tiny_http::Response::from_string("{}").with_status_code(202))
                .unwrap();
        }
    });
    let mut s = std::net::TcpStream::connect("127.0.0.1:43919").unwrap();
    use std::io::{Read, Write};
    s.write_all(
        b"POST /hook/x HTTP/1.1\r\nHost: l\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
    )
    .unwrap();
    let mut r = String::new();
    s.read_to_string(&mut r).unwrap();
    println!("2 loopback answer: {}", r.lines().next().unwrap());
    println!(
        "2 polled over channel: {:?}",
        rx.recv_timeout(std::time::Duration::from_secs(2))
    );
    h.join().unwrap();
    // LAN address: UDP connect trick finds the outbound interface address (no packet sent).
    let u = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    if u.connect("192.0.2.1:9").is_ok() {
        let ip = u.local_addr().unwrap().ip();
        let r = std::net::TcpStream::connect_timeout(
            &format!("{ip}:43919").parse().unwrap(),
            std::time::Duration::from_secs(2),
        );
        println!(
            "2 connect to own network address {ip}: {}",
            if r.is_err() {
                "refused (good)"
            } else {
                "ACCEPTED (bad)"
            }
        );
    }
    // 3. exit code and stdio pass-through.
    let st = Command::new(&me).arg("exit7").status().unwrap();
    println!("3 child exit code passed: {:?}", st.code());
}

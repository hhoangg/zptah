//! Linux-runnable tests: the shared protocol vectors (web/protocol/vectors.json), the published Noise IK
//! vectors the PWA and desktop also use, and a full link session against a fake desktop built on snow.

use crate::client::{
    close_action, origin_of, relay_url, run, wait_or_wake, CloseAction, Command, Config, Listener,
    Pacer, Status, PACE_BYTES_PER_SECOND,
};
use crate::ffi::{
    approval_can_allow, check_desktop_pin, parse_deep_link, workspace_alerts, AlertKind, DeepLink,
    PinCheck, Transcript, PAYMENT_APPROVAL_TITLE,
};
use crate::frame::{bytes_to_uuid, decode_frame, encode_frame, uuid_to_bytes, FrameType};
use crate::methods;
use crate::noise::{fingerprint, generate_keypair, prologue, public_key, Initiator};
use crate::plaintext::{
    decode_plaintext, encode_plaintext, split_message, Plaintext, MAX_MESSAGE_BYTES,
    MAX_MSG_PAYLOAD,
};
use crate::session::{EndReason, Event, LinkSession, RequestFailure, SessionKeys};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const VECTORS: &str = include_str!("../../../web/protocol/vectors.json");
const NOISE_VECTORS: &str =
    include_str!("../../../web/app/src/link/fixtures/noise-ik-chachapoly-sha256-vectors.json");

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

/// `{hex}` or `{prefix, fill, length}` (vectors.json byte strings).
fn bytes(v: &Value) -> Vec<u8> {
    if let Some(h) = v.get("hex") {
        return hex::decode(h.as_str().unwrap()).unwrap();
    }
    let mut out = hex::decode(v["prefix"].as_str().unwrap()).unwrap();
    let fill = hex::decode(v["fill"].as_str().unwrap()).unwrap()[0];
    out.resize(v["length"].as_u64().unwrap() as usize, fill);
    out
}

#[test]
fn frames_match_the_shared_vectors() {
    let v = vectors();
    let valid = v["frames"]["valid"].as_array().unwrap();
    assert!(!valid.is_empty());
    for case in valid {
        let frame = bytes(&case["frame"]);
        let d = &case["decoded"];
        let decoded = decode_frame(&frame).unwrap_or_else(|e| panic!("{}: {e}", case["name"]));
        assert_eq!(decoded.kind.name(), d["type"].as_str().unwrap());
        assert_eq!(decoded.kind as u8 as u64, d["typeCode"].as_u64().unwrap());
        assert_eq!(decoded.channel as u64, d["channel"].as_u64().unwrap());
        assert_eq!(
            bytes_to_uuid(&decoded.device_id),
            d["deviceId"].as_str().unwrap()
        );
        assert_eq!(decoded.body, bytes(&d["body"]));
        let encoded = encode_frame(
            decoded.kind,
            decoded.channel,
            &uuid_to_bytes(d["deviceId"].as_str().unwrap()).unwrap(),
            &decoded.body,
        )
        .unwrap();
        assert_eq!(encoded, frame, "{}", case["name"]);
    }
    for case in v["frames"]["invalid"].as_array().unwrap() {
        let error = decode_frame(&bytes(&case["frame"])).expect_err(case["name"].as_str().unwrap());
        assert_eq!(
            error.kind(),
            case["error"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn device_may_send_only_what_the_relay_allows() {
    let v = vectors();
    let allowed: Vec<&str> = v["constants"]["relay"]["deviceMaySend"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    for (name, code) in v["constants"]["frameTypes"].as_object().unwrap() {
        let kind = FrameType::from_code(code.as_u64().unwrap() as u8).unwrap();
        assert_eq!(kind.name(), name);
        assert_eq!(
            kind.device_may_send(),
            allowed.contains(&name.as_str()),
            "{name}"
        );
    }
}

#[test]
fn plaintexts_match_the_shared_vectors() {
    let v = vectors();
    for case in v["plaintext"]["valid"].as_array().unwrap() {
        let raw = bytes(&case["plaintext"]);
        let d = &case["decoded"];
        let expected = match d["kind"].as_str().unwrap() {
            "msg" => Plaintext::Msg(bytes(&d["payload"])),
            "chunk" => Plaintext::Chunk {
                msg_id: d["msgId"].as_u64().unwrap() as u32,
                index: d["index"].as_u64().unwrap() as u16,
                last: d["last"].as_bool().unwrap(),
                data: bytes(&d["data"]),
            },
            _ => Plaintext::Rekey,
        };
        assert_eq!(
            decode_plaintext(&raw).unwrap(),
            expected,
            "{}",
            case["name"]
        );
        assert_eq!(
            encode_plaintext(&expected).unwrap(),
            raw,
            "{}",
            case["name"]
        );
    }
    for case in v["plaintext"]["invalid"].as_array().unwrap() {
        let error =
            decode_plaintext(&bytes(&case["plaintext"])).expect_err(case["name"].as_str().unwrap());
        assert_eq!(
            error.kind(),
            case["error"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
    for case in v["plaintext"]["split"].as_array().unwrap() {
        let fill = hex::decode(case["messageFill"].as_str().unwrap()).unwrap()[0];
        let message = vec![fill; case["messageLength"].as_u64().unwrap() as usize];
        let parts = split_message(
            &message,
            case["msgId"].as_u64().unwrap() as u32,
            MAX_MESSAGE_BYTES,
        )
        .unwrap();
        let lengths: Vec<u64> = parts.iter().map(|p| p.len() as u64).collect();
        let expected: Vec<u64> = case["partLengths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap())
            .collect();
        assert_eq!(lengths, expected, "{}", case["name"]);
    }
}

#[test]
fn constants_match_the_shared_vectors() {
    let c = &vectors()["constants"];
    assert_eq!(
        c["frameHeaderSize"].as_u64().unwrap() as usize,
        crate::frame::FRAME_HEADER_SIZE
    );
    assert_eq!(
        c["maxFrameBody"].as_u64().unwrap() as usize,
        crate::frame::MAX_FRAME_BODY
    );
    assert_eq!(
        c["maxNoisePlaintext"].as_u64().unwrap() as usize,
        crate::plaintext::MAX_NOISE_PLAINTEXT
    );
    assert_eq!(
        c["maxMsgPayload"].as_u64().unwrap() as usize,
        MAX_MSG_PAYLOAD
    );
    assert_eq!(
        c["maxChunkData"].as_u64().unwrap() as usize,
        crate::plaintext::MAX_CHUNK_DATA
    );
    assert_eq!(
        c["maxReassembledBytes"].as_u64().unwrap() as usize,
        MAX_MESSAGE_BYTES
    );
    assert_eq!(
        c["protocolVersion"].as_u64().unwrap(),
        crate::session::PROTOCOL_VERSION
    );
}

#[test]
fn close_codes_follow_the_shared_table() {
    for entry in vectors()["close"].as_array().unwrap() {
        let code = entry["code"].as_u64().unwrap() as u16;
        let action = entry["device"]["action"].as_str().unwrap();
        let ours = close_action(code);
        let expected = match action {
            "reconnect_backoff" => CloseAction::Backoff,
            "reconnect_once" | "retry_once" | "reconnect_new_handshake" => CloseAction::Immediate,
            "backoff_60s" => CloseAction::Wait60,
            "login" => CloseAction::Login,
            "stop" => CloseAction::Stop(Box::leak(
                entry["device"]["message"]
                    .as_str()
                    .unwrap()
                    .to_owned()
                    .into_boxed_str(),
            )),
            other => panic!("unknown action {other}"),
        };
        assert_eq!(ours, expected, "close code {code}");
    }
}

#[test]
fn noise_ik_matches_the_published_vectors() {
    let file: Value = serde_json::from_str(NOISE_VECTORS).unwrap();
    let list = file["vectors"].as_array().unwrap();
    assert!(!list.is_empty());
    for v in list {
        let h = |k: &str| hex::decode(v[k].as_str().unwrap()).unwrap();
        let mut init = Initiator::with_ephemeral(
            &h("init_prologue"),
            &h("init_static"),
            &h("init_remote_static"),
            &h("init_ephemeral"),
        )
        .unwrap();
        let messages = v["messages"].as_array().unwrap();
        let m = |i: usize, k: &str| hex::decode(messages[i][k].as_str().unwrap()).unwrap();
        assert_eq!(
            init.write_hs1(&m(0, "payload")).unwrap(),
            m(0, "ciphertext"),
            "{} message 1",
            v["source"]
        );
        assert_eq!(
            init.read_hs2(&m(1, "ciphertext")).unwrap(),
            m(1, "payload"),
            "{} message 2",
            v["source"]
        );
        if let Some(hash) = v.get("handshake_hash").and_then(Value::as_str) {
            assert_eq!(hex::encode(init.handshake_hash()), hash);
        }
        let mut transport = init.into_transport().unwrap();
        for (i, message) in messages.iter().enumerate().skip(2) {
            let payload = hex::decode(message["payload"].as_str().unwrap()).unwrap();
            let ciphertext = hex::decode(message["ciphertext"].as_str().unwrap()).unwrap();
            if i % 2 == 0 {
                assert_eq!(
                    transport.encrypt(&payload).unwrap(),
                    ciphertext,
                    "transport {i}"
                );
            } else {
                assert_eq!(
                    transport.decrypt(&ciphertext).unwrap(),
                    payload,
                    "transport {i}"
                );
            }
        }
    }
}

#[test]
fn keys_and_fingerprints() {
    let (private, public) = generate_keypair();
    assert_eq!(public_key(&private).unwrap(), public);
    assert_eq!(fingerprint(&public).len(), 64);
    let p = prologue(&[1; 16], &[2; 16], 0x0102);
    assert_eq!(&p[..14], b"monoptah-web/1");
    assert_eq!(&p[p.len() - 2..], &[1, 2]);
    assert_eq!(p.len(), 14 + 34);
}

// --- A fake desktop: the responder side, built directly on snow ---

const DESKTOP_ID: &str = "11111111-2222-4333-8444-555555555555";
const DEVICE_ID: &str = "0b9a4f3e-7c1d-4e8a-9b2f-3d5c6e7f8a90";

struct FakeDesktop {
    hs: Option<snow::HandshakeState>,
    transport: Option<snow::TransportState>,
    channel: u16,
    reassembly: crate::plaintext::Reassembler,
}

impl FakeDesktop {
    fn new(private: &[u8]) -> Self {
        let p = prologue(
            &uuid_to_bytes(DESKTOP_ID).unwrap(),
            &uuid_to_bytes(DEVICE_ID).unwrap(),
            1,
        );
        let hs = snow::Builder::new(crate::noise::PROTOCOL_NAME.parse().unwrap())
            .local_private_key(private)
            .unwrap()
            .prologue(&p)
            .unwrap()
            .build_responder()
            .unwrap();
        Self {
            hs: Some(hs),
            transport: None,
            channel: 1,
            reassembly: Default::default(),
        }
    }

    /// Reads HS1, returns its JSON payload and the HS2 frame carrying `hs2_payload`.
    fn accept(&mut self, hs1_frame: &[u8], hs2_payload: Value) -> (Value, Vec<u8>) {
        let frame = decode_frame(hs1_frame).unwrap();
        assert_eq!(frame.kind, FrameType::Hs1);
        let mut hs = self.hs.take().unwrap();
        let mut buf = vec![0u8; 65535];
        let n = hs.read_message(&frame.body, &mut buf).unwrap();
        let hello: Value = serde_json::from_slice(&buf[..n]).unwrap();
        let n = hs
            .write_message(&serde_json::to_vec(&hs2_payload).unwrap(), &mut buf)
            .unwrap();
        let out = encode_frame(FrameType::Hs2, self.channel, &frame.device_id, &buf[..n]).unwrap();
        self.transport = Some(hs.into_transport_mode().unwrap());
        (hello, out)
    }

    fn send_raw(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; plaintext.len() + 16];
        let n = self
            .transport
            .as_mut()
            .unwrap()
            .write_message(plaintext, &mut buf)
            .unwrap();
        encode_frame(
            FrameType::Transport,
            self.channel,
            &uuid_to_bytes(DEVICE_ID).unwrap(),
            &buf[..n],
        )
        .unwrap()
    }

    /// Encrypts a message as MSG or CHUNKs.
    fn send(&mut self, message: &Value) -> Vec<Vec<u8>> {
        split_message(&serde_json::to_vec(message).unwrap(), 7, MAX_MESSAGE_BYTES)
            .unwrap()
            .iter()
            .map(|p| self.send_raw(p))
            .collect()
    }

    /// Decrypts device frames into the JSON messages they complete.
    fn receive(&mut self, frames: &[Vec<u8>]) -> Vec<Value> {
        let mut out = Vec::new();
        for f in frames {
            let frame = decode_frame(f).unwrap();
            assert_eq!(frame.kind, FrameType::Transport);
            assert_eq!(bytes_to_uuid(&frame.device_id), DEVICE_ID);
            let mut buf = vec![0u8; frame.body.len()];
            let n = self
                .transport
                .as_mut()
                .unwrap()
                .read_message(&frame.body, &mut buf)
                .unwrap();
            match self.reassembly.push(&buf[..n], Instant::now()).unwrap() {
                crate::plaintext::Pushed::Message(bytes) => {
                    out.push(serde_json::from_slice(&bytes).unwrap())
                }
                crate::plaintext::Pushed::Rekey => {
                    self.transport.as_mut().unwrap().rekey_incoming()
                }
                crate::plaintext::Pushed::Partial => {}
            }
        }
        out
    }
}

fn start_pair(hs2: Value) -> (LinkSession, FakeDesktop, Vec<Event>) {
    let (desktop_private, desktop_public) = generate_keypair();
    let (device_private, _) = generate_keypair();
    let mut desktop = FakeDesktop::new(&desktop_private);
    let keys = SessionKeys {
        desktop_id: uuid_to_bytes(DESKTOP_ID).unwrap(),
        device_id: uuid_to_bytes(DEVICE_ID).unwrap(),
        channel: 1,
        desktop_public_key: desktop_public,
        device_private_key: Zeroizing::new(device_private.to_vec()),
    };
    let (mut session, hs1) = LinkSession::start(keys, "zptah iOS", "zptah-ios/0.1").unwrap();
    let (hello, hs2_frame) = desktop.accept(&hs1, hs2);
    assert_eq!(hello, json!({ "name": "zptah iOS", "ua": "zptah-ios/0.1" }));
    let out = session.on_frame(&decode_frame(&hs2_frame).unwrap(), Instant::now());
    (session, desktop, out.events)
}

fn feed(session: &mut LinkSession, frames: Vec<Vec<u8>>) -> crate::session::Output {
    let mut all = crate::session::Output::default();
    for f in frames {
        let out = session.on_frame(&decode_frame(&f).unwrap(), Instant::now());
        all.frames.extend(out.frames);
        all.events.extend(out.events);
    }
    all
}

fn confirmed() -> Value {
    json!({ "type": "state", "state": "confirmed", "permission": "control", "proto": 1, "capabilities": ["approvals"], "desktop": { "name": "Example Desktop", "version": "1.2.3" } })
}

#[test]
fn session_handshakes_waits_for_state_and_answers_requests() {
    let (mut session, mut desktop, events) = start_pair(json!({ "proto": 1 }));
    assert!(events.is_empty());
    assert!(!session.ready());
    // Not confirmed yet: no requests.
    assert_eq!(
        session
            .request("workspace.list", json!({}), Instant::now())
            .unwrap_err(),
        RequestFailure::NotReady
    );

    let out = feed(
        &mut session,
        desktop.send(&json!({ "type": "state", "state": "pending" })),
    );
    assert!(matches!(&out.events[..], [Event::State(s)] if s["state"] == "pending"));
    let out = feed(&mut session, desktop.send(&confirmed()));
    assert!(matches!(&out.events[..], [Event::State(s)] if s["permission"] == "control"));
    assert!(session.confirmed());

    let (rid, frames) = session
        .request("workspace.list", json!({}), Instant::now())
        .unwrap();
    let sent = desktop.receive(&frames);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["method"], "workspace.list");
    assert_eq!(sent[0]["version"], 1);
    assert_eq!(sent[0]["rid"], rid);
    assert!(sent[0]["id"].as_str().unwrap().len() <= 128);
    assert!(sent[0].get("watch").is_none());

    let out = feed(&mut session, desktop.send(&json!({ "rid": rid, "ok": true, "result": { "monos": [], "sessions": [], "projects": [] } })));
    assert!(
        matches!(&out.events[..], [Event::Response { rid: r, result: Ok(v) }] if *r == rid && v["monos"].is_array())
    );

    // Desktop refusal keeps the code and retryAfter.
    let (rid, _) = session
        .request(
            "session.cancel",
            json!({ "conversationId": "c1" }),
            Instant::now(),
        )
        .unwrap();
    let out = feed(&mut session, desktop.send(&json!({ "rid": rid, "ok": false, "error": "Read only", "code": "read_only", "retryAfter": 3 })));
    assert!(
        matches!(&out.events[..], [Event::Response { result: Err(RequestFailure::Desktop { code: Some(c), retry_after: Some(3), .. }), .. }] if c == "read_only")
    );
}

#[test]
fn session_refuses_methods_outside_the_allow_list() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    feed(&mut session, desktop.send(&confirmed()));
    for method in [
        "terminal.open",
        "mono.delete",
        "device.enroll",
        "vault.reveal",
        "not.a.method",
    ] {
        assert_eq!(
            session
                .request(method, json!({}), Instant::now())
                .unwrap_err(),
            RequestFailure::MethodNotAllowed,
            "{method}"
        );
    }
}

#[test]
fn watch_acks_frames_heartbeats_and_cancel() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    feed(&mut session, desktop.send(&confirmed()));
    let (rid, frames) = session
        .request(
            "conversation.watch",
            json!({ "conversationId": "mono:m1", "tail": 30 }),
            Instant::now(),
        )
        .unwrap();
    let sent = desktop.receive(&frames);
    assert_eq!(sent[0]["watch"], true);
    // A frame before the ack is ignored.
    let early = feed(
        &mut session,
        desktop.send(&json!({ "rid": rid, "ok": true, "result": { "order": [] } })),
    );
    assert!(early.events.is_empty());
    let out = feed(
        &mut session,
        desktop.send(&json!({ "rid": rid, "ok": true, "watching": true })),
    );
    assert_eq!(out.events, vec![Event::WatchAck { rid }]);
    let out = feed(
        &mut session,
        desktop.send(&json!({ "rid": rid, "ok": true, "heartbeat": true })),
    );
    assert_eq!(out.events, vec![Event::WatchHeartbeat { rid }]);
    let frame = json!({ "busy": true, "older": false, "order": ["t1"], "turns": [{ "id": "t1", "items": [] }], "usageLimit": null });
    let out = feed(
        &mut session,
        desktop.send(&json!({ "rid": rid, "ok": true, "result": frame })),
    );
    assert_eq!(out.events, vec![Event::WatchFrame { rid, frame }]);
    let cancel = session.cancel_watch(rid, Instant::now());
    assert_eq!(
        desktop.receive(&cancel),
        vec![json!({ "rid": rid, "cancel": true })]
    );
    assert!(!session.has_watch(rid));
}

#[test]
fn large_responses_are_reassembled_from_chunks() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    feed(&mut session, desktop.send(&confirmed()));
    let (rid, _) = session
        .request(
            "conversation.read",
            json!({ "conversationId": "c1" }),
            Instant::now(),
        )
        .unwrap();
    let big = "x".repeat(200_000);
    let frames = desktop.send(&json!({ "rid": rid, "ok": true, "result": { "text": big } }));
    assert!(frames.len() > 3);
    let out = feed(&mut session, frames);
    assert!(
        matches!(&out.events[..], [Event::Response { result: Ok(v), .. }] if v["text"].as_str().unwrap().len() == 200_000)
    );
}

#[test]
fn rekey_from_the_desktop_is_followed() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    let rekey = desktop.send_raw(&encode_plaintext(&Plaintext::Rekey).unwrap());
    desktop.transport.as_mut().unwrap().rekey_outgoing();
    let mut frames = vec![rekey];
    frames.extend(desktop.send(&confirmed()));
    let out = feed(&mut session, frames);
    assert!(matches!(&out.events[..], [Event::State(_)]));
}

#[test]
fn device_rekeys_on_schedule_and_the_desktop_follows() {
    let (desktop_private, desktop_public) = generate_keypair();
    let (device_private, _) = generate_keypair();
    let p = prologue(&[3; 16], &[4; 16], 1);
    let mut init = Initiator::new(&p, &device_private, &desktop_public).unwrap();
    let mut resp = snow::Builder::new(crate::noise::PROTOCOL_NAME.parse().unwrap())
        .local_private_key(&desktop_private)
        .unwrap()
        .prologue(&p)
        .unwrap()
        .build_responder()
        .unwrap();
    let mut buf = vec![0u8; 65535];
    let hs1 = init.write_hs1(b"{}").unwrap();
    resp.read_message(&hs1, &mut buf).unwrap();
    let n = resp.write_message(b"{\"proto\":1}", &mut buf).unwrap();
    init.read_hs2(&buf[..n]).unwrap();
    let now = Instant::now();
    let mut channel = crate::channel::SecureChannel::with_schedule(
        init.into_transport().unwrap(),
        now,
        2,
        std::time::Duration::from_secs(3600),
    );
    let mut desktop = resp.into_transport_mode().unwrap();
    let mut seen = Vec::new();
    for i in 0..5 {
        for body in channel.seal(format!("m{i}").as_bytes(), now).unwrap() {
            let n = desktop.read_message(&body, &mut buf).unwrap();
            match decode_plaintext(&buf[..n]).unwrap() {
                Plaintext::Rekey => desktop.rekey_incoming(),
                Plaintext::Msg(m) => seen.push(String::from_utf8(m).unwrap()),
                other => panic!("{other:?}"),
            }
        }
    }
    assert_eq!(seen, ["m0", "m1", "m2", "m3", "m4"]);
    assert_eq!(channel.rekeys_sent, 2);
}

#[test]
fn version_mismatches_end_the_session() {
    let (_, _, events) = start_pair(json!({ "proto": 2 }));
    assert!(events.contains(&Event::Ended(EndReason::UnsupportedProto)));
    let (_, _, events) = start_pair(json!({ "proto": 0 }));
    assert!(events.contains(&Event::Ended(EndReason::ProtocolError)));
    let (_, _, events) = start_pair(json!({}));
    assert!(events.contains(&Event::Ended(EndReason::ProtocolError)));
}

#[test]
fn bye_ends_the_session_and_fails_what_is_open() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    feed(&mut session, desktop.send(&confirmed()));
    let (rid, _) = session
        .request("workspace.list", json!({}), Instant::now())
        .unwrap();
    let (wrid, _) = session
        .request(
            "conversation.watch",
            json!({ "conversationId": "c1" }),
            Instant::now(),
        )
        .unwrap();
    let bye = encode_frame(FrameType::Bye, 1, &uuid_to_bytes(DEVICE_ID).unwrap(), &[]).unwrap();
    let out = feed(&mut session, vec![bye]);
    assert!(out.frames.is_empty(), "no BYE back after a BYE");
    assert!(out.events.contains(&Event::Response {
        rid,
        result: Err(RequestFailure::SessionEnded)
    }));
    assert!(out.events.contains(&Event::WatchClosed {
        rid: wrid,
        error: RequestFailure::SessionEnded
    }));
    assert_eq!(out.events.last(), Some(&Event::Ended(EndReason::Bye)));
    assert!(session.ended());
}

#[test]
fn a_tampered_transport_body_ends_the_session() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    let mut frame = desktop.send(&confirmed()).remove(0);
    let last = frame.len() - 1;
    frame[last] ^= 1;
    let out = feed(&mut session, vec![frame]);
    assert_eq!(out.events, vec![Event::Ended(EndReason::DecryptFailed)]);
    assert_eq!(decode_frame(&out.frames[0]).unwrap().kind, FrameType::Bye);
}

#[test]
fn presence_ctrl_and_relay_errors() {
    let (mut session, _desktop, _) = start_pair(json!({ "proto": 1 }));
    let ctrl = encode_frame(
        FrameType::Ctrl,
        0,
        &[0; 16],
        br#"{"t":"presence","desktop":"offline"}"#,
    )
    .unwrap();
    assert_eq!(
        feed(&mut session, vec![ctrl]).events,
        vec![Event::Presence { online: false }]
    );
    let error = encode_frame(
        FrameType::Error,
        1,
        &[0; 16],
        br#"{"code":"desktop_offline"}"#,
    )
    .unwrap();
    let out = feed(&mut session, vec![error]);
    assert_eq!(
        out.events,
        vec![
            Event::RelayError {
                code: "desktop_offline".into()
            },
            Event::Ended(EndReason::RelayError)
        ]
    );
}

#[test]
fn presence_reports_are_only_sent_when_confirmed() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    assert!(session
        .presence(Some(("session", "s1")), Instant::now())
        .is_empty());
    feed(&mut session, desktop.send(&confirmed()));
    let frames = session.presence(Some(("mono", "m1")), Instant::now());
    assert_eq!(
        desktop.receive(&frames),
        vec![json!({ "t": "presence", "version": 1, "target": { "kind": "mono", "id": "m1" } })]
    );
    let frames = session.presence(Some(("terminal", "x")), Instant::now());
    assert_eq!(desktop.receive(&frames)[0]["target"], Value::Null);
}

#[test]
fn app_methods_exist_in_the_registry_with_an_allowed_class() {
    for method in methods::APP_METHODS {
        let class = methods::method_class(method)
            .unwrap_or_else(|| panic!("{method} is not in methods.json"));
        assert!(
            methods::ALLOWED_CLASSES.contains(&class),
            "{method} has class {class}"
        );
        assert!(methods::is_allowed(method));
    }
    let mut seen = std::collections::HashSet::new();
    for method in methods::APP_METHODS {
        assert!(seen.insert(method), "{method} is listed twice");
    }
    // In the registry and open to a web device, but not part of the phone: the list alone keeps them out.
    for method in [
        // Need a passkey ticket, which the app cannot get.
        "vault.reveal",
        "vault.remove",
        "device.confirm",
        "workflows.list",
        "mono.delete",
        "mono.saveFile",
        "device.enroll",
    ] {
        assert!(
            methods::method_class(method).is_some(),
            "{method} is in methods.json"
        );
        assert!(
            !methods::is_allowed(method),
            "{method} is not for the phone"
        );
    }
    assert_eq!(methods::method_class("conversation.watch"), Some("read"));
    assert!(!methods::is_allowed("terminal.write"));
}

#[test]
fn transcript_frames_apply_like_the_pwa() {
    let t = Transcript::new();
    let first = t
        .apply(
            json!({ "busy": true, "older": false, "order": ["a", "b"], "turns": [
        { "id": "a", "items": [{ "type": "user", "text": "hi" }] },
        { "id": "b", "items": [{ "type": "text", "text": "Hel", "streaming": true }] }
    ], "approvals": [{ "requestId": "r1", "label": "Run", "detail": "ls" }] })
            .to_string(),
        )
        .unwrap();
    assert_eq!(first.busy, Some(true));
    assert!(first.approvals_json.unwrap().contains("r1"));
    let turns: Value = serde_json::from_str(&first.turns_json).unwrap();
    assert_eq!(turns.as_array().unwrap().len(), 2);

    let second = t.apply(json!({ "busy": false, "order": ["a", "b"], "turns": [], "patches": [
        { "id": "b", "edits": [{ "path": ["items", 0, "text"], "from": 3, "append": "lo" }, { "path": ["items", 0, "streaming"], "remove": true }, { "path": ["items", 1], "value": { "type": "notice", "text": "done" } }] }
    ] }).to_string()).unwrap();
    let turns: Value = serde_json::from_str(&second.turns_json).unwrap();
    assert_eq!(
        turns[1]["items"][0],
        json!({ "type": "text", "text": "Hello" })
    );
    assert_eq!(turns[1]["items"][1]["text"], "done");
    assert_eq!(second.busy, Some(false));
    assert!(
        second.approvals_json.is_none(),
        "unchanged approvals stay None"
    );

    // An append from the wrong offset or a turn this client never got needs a fresh watch.
    assert!(t.apply(json!({ "order": ["a", "b"], "patches": [{ "id": "b", "edits": [{ "path": ["items", 0, "text"], "from": 1, "append": "x" }] }] }).to_string()).is_none());
    assert!(t
        .apply(json!({ "order": ["a", "zz"] }).to_string())
        .is_none());
    // An error frame keeps the turns.
    let err = t.apply(json!({ "error": "gone" }).to_string()).unwrap();
    assert_eq!(err.error.as_deref(), Some("gone"));
    // Append offsets count UTF-16 units, like JavaScript.
    let u = Transcript::new();
    u.apply(json!({ "order": ["a"], "turns": [{ "id": "a", "items": [{ "type": "text", "text": "😀" }] }] }).to_string()).unwrap();
    let ok = u.apply(json!({ "order": ["a"], "patches": [{ "id": "a", "edits": [{ "path": ["items", 0, "text"], "from": 2, "append": "!" }] }] }).to_string()).unwrap();
    assert!(ok.turns_json.contains("😀!"));
}

#[test]
fn deep_links() {
    assert_eq!(
        parse_deep_link("zptah://session/abc-123".into()),
        Some(DeepLink::Session {
            id: "abc-123".into()
        })
    );
    assert_eq!(
        parse_deep_link("zptah://mono/m%3A1".into()),
        Some(DeepLink::Mono { id: "m:1".into() })
    );
    assert_eq!(parse_deep_link("zptah://mono/".into()), None);
    assert_eq!(parse_deep_link("zptah://session/a/b".into()), None);
    assert_eq!(parse_deep_link("zptah://settings/x".into()), None);
    assert_eq!(parse_deep_link("https://session/abc".into()), None);
    assert_eq!(parse_deep_link("zptah://session/a%20b".into()), None);
}

#[test]
fn desktop_pins() {
    let (_, public) = generate_keypair();
    let fp = fingerprint(&public);
    assert_eq!(
        check_desktop_pin(public.clone(), fp.clone(), None),
        PinCheck::New
    );
    assert_eq!(
        check_desktop_pin(public.clone(), fp.to_uppercase(), Some(public.clone())),
        PinCheck::Match
    );
    assert_eq!(
        check_desktop_pin(public.clone(), fp.clone(), Some(vec![9; 32])),
        PinCheck::Changed
    );
    assert_eq!(
        check_desktop_pin(public, "00".repeat(32), None),
        PinCheck::Invalid
    );
}

#[test]
fn workspace_alerts_report_new_waits_and_finished_turns() {
    let before = json!({ "sessions": [
        { "id": "s1", "title": "Fix tests", "busy": true },
        { "id": "s2", "title": "Mono chat", "monoId": "m1", "busy": false },
        { "id": "s3", "title": "Done", "busy": true }
    ] });
    let after = json!({ "sessions": [
        { "id": "s1", "title": "Fix tests", "busy": true, "waiting": "approval" },
        { "id": "s2", "title": "Mono chat", "monoId": "m1", "busy": true, "waiting": "question" },
        { "id": "s3", "title": "Done", "busy": false },
        { "id": "s4", "title": "New", "waiting": "approval" }
    ] });
    let alerts = workspace_alerts(before.to_string(), after.to_string());
    assert_eq!(alerts.len(), 3);
    assert_eq!(
        (
            alerts[0].kind == AlertKind::Approval,
            alerts[0].target.as_str(),
            alerts[0].id.as_str()
        ),
        (true, "session", "s1")
    );
    assert_eq!(
        (
            alerts[1].kind == AlertKind::Question,
            alerts[1].target.as_str(),
            alerts[1].id.as_str()
        ),
        (true, "mono", "m1")
    );
    assert!(alerts[2].kind == AlertKind::Finished);
    // A wait that was already there is not announced twice.
    assert!(workspace_alerts(after.to_string(), after.to_string()).is_empty());
}

#[test]
fn relay_urls_and_origins() {
    assert_eq!(
        relay_url("https://zptah.app", DESKTOP_ID, DEVICE_ID).unwrap(),
        format!("wss://zptah.app/relay/device/{DESKTOP_ID}?device={DEVICE_ID}")
    );
    assert_eq!(
        relay_url("http://localhost:8787/", DESKTOP_ID, DEVICE_ID).unwrap(),
        format!("ws://localhost:8787/relay/device/{DESKTOP_ID}?device={DEVICE_ID}")
    );
    assert!(relay_url("http://example.com", DESKTOP_ID, DEVICE_ID).is_err());
    assert!(relay_url("https://example.com", "nope", DEVICE_ID).is_err());
    assert_eq!(
        origin_of("https://zptah.app/app/x").unwrap(),
        "https://zptah.app"
    );
}

#[test]
fn rids_are_not_reused_by_a_later_session() {
    let mut seen = std::collections::HashSet::new();
    for _ in 0..2 {
        let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
        feed(&mut session, desktop.send(&confirmed()));
        for method in ["conversation.watch", "workspace.list"] {
            let (rid, _) = session.request(method, json!({}), Instant::now()).unwrap();
            assert!(seen.insert(rid), "rid {rid} was used before");
        }
    }
}

fn local_config(port: u16, desktop_public: Vec<u8>, device_private: &[u8]) -> Config {
    Config {
        base_url: format!("http://127.0.0.1:{port}"),
        desktop_id: DESKTOP_ID.into(),
        device_id: DEVICE_ID.into(),
        channel: 1,
        desktop_public_key: desktop_public,
        device_private_key: Zeroizing::new(device_private.to_vec()),
        device_name: "zptah iOS".into(),
        user_agent: "zptah-ios/0.1".into(),
        session_cookie: Zeroizing::new("test-cookie".into()),
        rekey_after_messages: crate::channel::REKEY_AFTER_MESSAGES,
    }
}

#[test]
fn a_repeated_command_keeps_the_id_it_was_given() {
    let (mut session, mut desktop, _) = start_pair(json!({ "proto": 1 }));
    feed(&mut session, desktop.send(&confirmed()));
    let mut send = |id: Option<&str>| {
        let params = json!({ "conversationId": "c1", "text": "hi" });
        let id = id.map(str::to_owned);
        let (rid, frames) = session
            .request_as(id, "conversation.send", params, Instant::now())
            .unwrap();
        let sent = desktop.receive(&frames).remove(0);
        (rid, sent["id"].as_str().unwrap().to_owned())
    };
    let (first, id) = send(Some("abc"));
    let (second, again) = send(Some("abc"));
    assert_eq!((id.as_str(), again.as_str()), ("abc", "abc"));
    assert_ne!(first, second, "each try has its own rid");
    let (a, b) = (send(None).1, send(None).1);
    assert_ne!(a, b);
    for bad in [String::new(), "x".repeat(129)] {
        let sent = session.request_as(Some(bad), "workspace.list", json!({}), Instant::now());
        assert_eq!(sent.err(), Some(RequestFailure::InvalidFrame));
    }
}

#[test]
fn only_a_call_that_changes_something_keeps_its_command_id() {
    for method in [
        "conversation.send",
        "session.start",
        "session.answerApproval",
        "project.gitAction",
        "vault.add",
    ] {
        assert!(methods::keeps_command_id(method), "{method}");
    }
    for method in [
        "workspace.list",
        "conversation.read",
        "device.selection",
        "vault.list",
        "vault.update",
        "vault.reveal",
        "vault.remove",
    ] {
        assert!(!methods::keeps_command_id(method), "{method}");
    }
}

/// Close codes 4008 and 4010 ask for a minute; only leaving ends that wait early.
#[tokio::test(start_paused = true)]
async fn a_wake_does_not_cut_a_pause_the_relay_asked_for() {
    let (commands, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let minute = Duration::from_secs(60);
    for wakes in [true, false] {
        assert!(commands.send(Command::Wake).is_ok());
        let start = tokio::time::Instant::now();
        assert!(wait_or_wake(minute, wakes, &mut receiver).await);
        assert_eq!(start.elapsed() >= minute, !wakes);
    }
    assert!(commands.send(Command::Close).is_ok());
    assert!(!wait_or_wake(minute, false, &mut receiver).await);
}

struct Statuses(tokio::sync::mpsc::UnboundedSender<Status>);

impl Listener for Statuses {
    fn on_status(&self, status: Status) {
        let _ = self.0.send(status);
    }
    fn on_state(&self, _: Value) {}
    fn on_watch_frame(&self, _: u32, _: Value) {}
    fn on_watch_closed(&self, _: u32, _: Option<RequestFailure>) {}
    fn on_presence(&self, _: bool) {}
}

/// The relay takes the socket and never answers the upgrade; the user picks another computer meanwhile.
#[tokio::test]
async fn close_ends_a_link_that_is_still_connecting() {
    let (_, desktop_public) = generate_keypair();
    let (device_private, _) = generate_keypair();
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let (status_tx, mut statuses) = tokio::sync::mpsc::unbounded_channel();
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let config = local_config(port, desktop_public, &device_private);
    let client = tokio::spawn(run(
        config,
        std::sync::Arc::new(Statuses(status_tx)),
        command_rx,
    ));
    let (_held, _) = server.accept().await.unwrap();

    let (reply, answer) = tokio::sync::oneshot::channel();
    let request = Command::Request {
        id: None,
        method: "workspace.list".into(),
        params: json!({}),
        reply,
    };
    assert!(commands.send(request).is_ok());
    assert!(commands.send(Command::Close).is_ok());

    // Far below `OPEN_TIMEOUT`, which is when it ended before.
    tokio::time::timeout(Duration::from_secs(5), client)
        .await
        .expect("Close ends it at once")
        .unwrap();
    assert_eq!(answer.await.unwrap(), Err(RequestFailure::NotReady));
    assert_eq!(statuses.recv().await, Some(Status::Connecting));
    assert_eq!(statuses.recv().await, None, "nothing after Close");
}

/// The other tests use `ws://localhost`; the app always uses TLS, which panics when rustls has no crypto provider.
#[tokio::test]
async fn an_https_server_is_reached_over_tls() {
    use tokio::io::AsyncReadExt;

    let (_, desktop_public) = generate_keypair();
    let (device_private, _) = generate_keypair();
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let mut config = local_config(port, desktop_public, &device_private);
    config.base_url = format!("https://localhost:{port}");
    let (status_tx, mut statuses) = tokio::sync::mpsc::unbounded_channel();
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let client = tokio::spawn(run(
        config,
        std::sync::Arc::new(Statuses(status_tx)),
        command_rx,
    ));
    let first_byte = tokio::time::timeout(Duration::from_secs(20), async {
        let (mut socket, _) = server.accept().await.unwrap();
        socket.read_u8().await
    })
    .await
    .expect("a connection");
    assert_eq!(first_byte.ok(), Some(0x16), "a TLS handshake record");
    let mut seen = Vec::new();
    while !matches!(seen.last(), Some(Status::Offline)) {
        let status = tokio::time::timeout(Duration::from_secs(20), statuses.recv())
            .await
            .expect("a status")
            .expect("the client runs");
        seen.push(status);
    }
    assert!(commands.send(Command::Close).is_ok());
    client.await.unwrap();
}

/// The real driver against a local relay that drops the socket once: the reopened watch gets a new rid.
#[tokio::test]
async fn a_watch_reopened_after_a_reconnect_gets_a_new_rid() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
    use tokio_tungstenite::tungstenite::Message;

    let (desktop_private, desktop_public) = generate_keypair();
    let (device_private, _) = generate_keypair();
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let relay = tokio::spawn(async move {
        let mut rids = Vec::new();
        for _ in 0..2 {
            let (stream, _) = server.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut desktop = FakeDesktop::new(&desktop_private);
            let Some(Ok(Message::Binary(hs1))) = ws.next().await else {
                panic!("no HS1");
            };
            let (_, hs2) = desktop.accept(&hs1, json!({ "proto": 1 }));
            ws.send(Message::Binary(hs2.into())).await.unwrap();
            for frame in desktop.send(&confirmed()) {
                ws.send(Message::Binary(frame.into())).await.unwrap();
            }
            let Some(Ok(Message::Binary(watch))) = ws.next().await else {
                panic!("no watch request");
            };
            let rid = desktop.receive(&[watch.to_vec()])[0]["rid"].clone();
            rids.push(rid.clone());
            for frame in desktop.send(&json!({ "rid": rid, "ok": true, "watching": true })) {
                ws.send(Message::Binary(frame.into())).await.unwrap();
            }
            // 1001: the relay goes away, the device reconnects at once.
            let close = CloseFrame {
                code: CloseCode::Away,
                reason: "".into(),
            };
            ws.close(Some(close)).await.unwrap();
            while let Some(Ok(_)) = ws.next().await {}
        }
        rids
    });

    let config = local_config(port, desktop_public, &device_private);
    let (status_tx, mut statuses) = tokio::sync::mpsc::unbounded_channel();
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let client = tokio::spawn(run(
        config,
        std::sync::Arc::new(Statuses(status_tx)),
        command_rx,
    ));
    let mut rids = Vec::new();
    while rids.len() < 2 {
        let status = tokio::time::timeout(Duration::from_secs(20), statuses.recv())
            .await
            .expect("a status")
            .expect("the client runs");
        if matches!(status, Status::Confirmed { .. }) {
            let (reply, answer) = tokio::sync::oneshot::channel();
            let watch = Command::Watch {
                method: "conversation.watch".into(),
                params: json!({ "conversationId": "c1" }),
                reply,
            };
            assert!(commands.send(watch).is_ok());
            rids.push(answer.await.unwrap().unwrap());
        }
    }
    let sent = relay.await.unwrap();
    assert_eq!(sent, vec![json!(rids[0]), json!(rids[1])]);
    assert_ne!(rids[0], rids[1]);
    assert!(commands.send(Command::Close).is_ok());
    client.await.unwrap();
}

/// What the relay and the desktop do on one connection of the phone.
#[derive(Clone, Copy, PartialEq)]
enum Scene {
    /// The desktop does not know the device: BYE to its HS1.
    Refuse,
    /// Confirmed, then BYE: the desktop restarted and has no session.
    ConfirmThenBye,
    /// Confirmed, then the desktop joins the relay again.
    ConfirmThenRejoin,
    /// Confirmed, then `state: revoked`.
    ConfirmThenRevoke,
    /// Confirmed, then nothing is ever answered, not even a ping.
    ConfirmThenSilence,
    Confirm,
}

/// Runs the client against `scenes`, one per connection, until `last`; wakes it at every Confirmed if `wake`.
async fn play(scenes: &'static [Scene], wake: bool, last: fn(&[Status]) -> bool) -> Vec<Status> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (desktop_private, desktop_public) = generate_keypair();
    let (device_private, _) = generate_keypair();
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let relay = tokio::spawn(async move {
        let presence = |online: bool| {
            let body =
                json!({ "t": "presence", "desktop": if online { "online" } else { "offline" } })
                    .to_string();
            let desktop = uuid_to_bytes(DESKTOP_ID).unwrap();
            let frame = encode_frame(FrameType::Ctrl, 0, &desktop, body.as_bytes()).unwrap();
            Message::Binary(frame.into())
        };
        let bye = || {
            let device = uuid_to_bytes(DEVICE_ID).unwrap();
            Message::Binary(
                encode_frame(FrameType::Bye, 1, &device, &[])
                    .unwrap()
                    .into(),
            )
        };
        let mut open = Vec::new();
        for scene in scenes {
            let (stream, _) = server.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.send(presence(true)).await.unwrap();
            let Some(Ok(Message::Binary(hs1))) = ws.next().await else {
                panic!("no HS1");
            };
            if *scene == Scene::Refuse {
                ws.send(bye()).await.unwrap();
                open.push(ws);
                continue;
            }
            let mut desktop = FakeDesktop::new(&desktop_private);
            let (_, hs2) = desktop.accept(&hs1, json!({ "proto": 1 }));
            ws.send(Message::Binary(hs2.into())).await.unwrap();
            let mut frames = desktop.send(&confirmed());
            if *scene == Scene::ConfirmThenRevoke {
                frames.extend(desktop.send(&json!({ "type": "state", "state": "revoked" })));
            }
            for frame in frames {
                ws.send(Message::Binary(frame.into())).await.unwrap();
            }
            match scene {
                Scene::ConfirmThenBye => ws.send(bye()).await.unwrap(),
                Scene::ConfirmThenRejoin => {
                    ws.send(presence(false)).await.unwrap();
                    ws.send(presence(true)).await.unwrap();
                }
                _ => {}
            }
            // Kept open: only the client may decide that the link is over.
            open.push(ws);
        }
        std::future::pending::<()>().await;
        drop(open);
    });

    let (status_tx, mut statuses) = tokio::sync::mpsc::unbounded_channel();
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let client = tokio::spawn(run(
        local_config(port, desktop_public, &device_private),
        std::sync::Arc::new(Statuses(status_tx)),
        command_rx,
    ));
    let mut seen = Vec::new();
    loop {
        let status = tokio::time::timeout(Duration::from_secs(20), statuses.recv())
            .await
            .unwrap_or_else(|_| panic!("nothing new after {seen:?}"))
            .expect("the client runs");
        if wake && matches!(status, Status::Confirmed { .. }) {
            assert!(commands.send(Command::Wake).is_ok());
        }
        seen.push(status);
        if last(&seen) {
            break;
        }
    }
    assert!(commands.send(Command::Close).is_ok());
    client.await.unwrap();
    relay.abort();
    seen
}

fn is_confirmed(status: &Status) -> bool {
    matches!(status, Status::Confirmed { .. })
}

fn is_stopped(status: &Status) -> bool {
    matches!(status, Status::Stopped { .. })
}

/// Right after the grant request the desktop has not heard of the device yet.
#[tokio::test]
async fn a_desktop_that_does_not_know_the_device_yet_is_tried_again() {
    let scenes = &[Scene::Refuse, Scene::Refuse, Scene::Confirm];
    play(scenes, false, |seen| {
        assert!(!seen.iter().any(is_stopped), "gave up: {seen:?}");
        seen.iter().any(is_confirmed)
    })
    .await;
}

#[tokio::test]
async fn a_desktop_that_keeps_refusing_stops_the_link() {
    let seen = play(&[Scene::Refuse; 4], false, |seen| {
        seen.iter().any(is_stopped)
    })
    .await;
    let connections = seen.iter().filter(|s| matches!(s, Status::Connecting));
    assert_eq!(connections.count(), 4);
}

fn confirmed_twice(seen: &[Status]) -> bool {
    assert!(!seen.iter().any(is_stopped), "gave up: {seen:?}");
    seen.iter().filter(|s| is_confirmed(s)).count() == 2
}

#[tokio::test]
async fn a_desktop_without_our_session_gets_a_new_handshake() {
    let scenes = &[Scene::ConfirmThenBye, Scene::Confirm];
    play(scenes, false, confirmed_twice).await;
}

/// An idle phone sends nothing, so only the presence tells it that its session is gone.
#[tokio::test]
async fn a_desktop_that_joins_again_gets_a_new_handshake() {
    let scenes = &[Scene::ConfirmThenRejoin, Scene::Confirm];
    play(scenes, false, confirmed_twice).await;
}

#[tokio::test]
async fn a_wake_replaces_a_socket_that_went_silent() {
    let scenes = &[Scene::ConfirmThenSilence, Scene::Confirm];
    play(scenes, true, confirmed_twice).await;
}

#[tokio::test]
async fn a_revoke_on_the_desktop_stops_the_link() {
    let seen = play(&[Scene::ConfirmThenRevoke], false, |seen| {
        seen.last().is_some_and(is_stopped)
    })
    .await;
    let Some(Status::Stopped { reason, .. }) = seen.last() else {
        panic!("not stopped: {seen:?}");
    };
    assert_eq!(reason, "revoked");
}

#[test]
fn outgoing_frames_are_paced_under_the_relay_quota() {
    let start = Instant::now();
    let mut pacer = Pacer::new(start);
    assert_eq!(pacer.pop(start), Err(None));
    // An 8 MiB message is 129 frames: never more than the quota's rate plus one bucket.
    let frames: Vec<Vec<u8>> = (0..129u8).map(|i| vec![i; 65_535]).collect();
    pacer.push(frames.clone());
    assert!(pacer.delay() > Duration::from_secs(7));
    let (mut now, mut sent) = (start, Vec::new());
    loop {
        match pacer.pop(now) {
            Ok(frame) => {
                sent.push(frame);
                let elapsed = now.duration_since(start).as_secs_f64();
                let allowed = PACE_BYTES_PER_SECOND * (elapsed + 1.0) + 1.0;
                assert!(
                    (sent.len() * 65_535) as f64 <= allowed,
                    "too fast at {elapsed}s"
                );
            }
            Err(Some(wait)) => now += wait,
            Err(None) => break,
        }
    }
    assert_eq!(sent, frames, "nothing lost or reordered");

    // Small frames: the burst, then the message rate.
    let mut pacer = Pacer::new(start);
    pacer.push(vec![vec![0]; 100]);
    assert_eq!(std::iter::from_fn(|| pacer.pop(start).ok()).count(), 90);
    let second = start + Duration::from_secs(1);
    assert_eq!(std::iter::from_fn(|| pacer.pop(second).ok()).count(), 10);
}

#[test]
fn allow_is_offered_only_where_the_desktop_leaves_it() {
    let can = |approval: Value| approval_can_allow(approval.to_string());
    let plain =
        json!({ "requestId": "r1", "label": "Run a command", "detail": "ls", "truncated": false });
    assert!(can(plain.clone()));
    let with = |key: &str, value: Value| {
        let mut approval = plain.clone();
        approval[key] = value;
        approval
    };
    assert!(!can(with("truncated", json!(true))));
    assert!(!can(with("answerable", json!(false))));
    assert!(!can(with("label", json!(PAYMENT_APPROVAL_TITLE))));
    assert!(!can(with("requestId", json!(7))));
    assert!(!approval_can_allow("not json".into()));
}

/// A desktop rename of the payment card must fail here, not silently let a phone allow a payment.
#[test]
fn the_payment_title_is_the_desktops() {
    let gate = include_str!("../../../crates/monocode-core/src/mono/browser/gate.rs");
    let line = format!("Category::Payment => \"{PAYMENT_APPROVAL_TITLE}\"");
    assert!(gate.contains(&line));
}

#[test]
fn usage_limit_and_cloud_state_are_passed_on() {
    let transcript = crate::ffi::Transcript::new();
    let update = transcript
        .apply(
            json!({ "usageLimit": { "token": "t" }, "cloud": { "kind": "sandbox" } }).to_string(),
        )
        .expect("a frame without turns");
    assert_eq!(update.usage_limit_json.as_deref(), Some(r#"{"token":"t"}"#));
    assert_eq!(update.cloud_json.as_deref(), Some(r#"{"kind":"sandbox"}"#));
    let update = transcript
        .apply(json!({ "usageLimit": null }).to_string())
        .expect("a frame that clears the limit");
    assert_eq!(update.usage_limit_json.as_deref(), Some("null"));
    assert_eq!(update.cloud_json, None, "not sent again, not changed");
}

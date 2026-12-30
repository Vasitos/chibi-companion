import test from "node:test";
import assert from "node:assert/strict";
import worker, { validateTopic, validateCiphertext, ChibiRoomCore } from "../src/index.mjs";

class FakeSocket {
  constructor() {
    this.sent = [];
    this.closed = null;
    this.attachment = null;
  }
  send(data) {
    this.sent.push(JSON.parse(data));
  }
  close(code = 1000, reason = "") {
    this.closed = { code, reason };
  }
  serializeAttachment(obj) {
    this.attachment = structuredClone(obj);
  }
  deserializeAttachment() {
    return this.attachment ? structuredClone(this.attachment) : null;
  }
}

class FakeRoomCtx {
  constructor() {
    this.sockets = new Set();
  }
  acceptWebSocket(ws) {
    this.sockets.add(ws);
  }
  getWebSockets() {
    return [...this.sockets];
  }
  remove(ws) {
    this.sockets.delete(ws);
  }
}

const VALID_TOPIC = "chibi-v1-0123456789abcdef0123456789abcdef";
const VALID_WIRE = "v1:" + "A".repeat(80);

test("validates strict topic hash and E2EE ciphertext envelope", () => {
  assert.equal(validateTopic(VALID_TOPIC), true);
  assert.equal(validateTopic("chibi-v1-short"), false);
  assert.equal(validateTopic("../etc/passwd"), false);
  assert.equal(validateTopic("chibi-v1-" + "Z".repeat(32)), false);

  assert.equal(validateCiphertext(VALID_WIRE), true);
  assert.equal(validateCiphertext("plaintext-hello"), false);
  assert.equal(validateCiphertext("v1:short"), false);
  assert.equal(validateCiphertext("v1:" + "A".repeat(5000)), false);
  assert.equal(validateCiphertext("v1:" + "A".repeat(40) + " bad space"), false);
});

test("health endpoint returns 200 ok and invalid topics return 400", async () => {
  const health = await worker.fetch(new Request("https://relay.example.com/health"), {});
  assert.equal(health.status, 200);
  const body = await health.json();
  assert.equal(body.ok, true);

  const bad = await worker.fetch(new Request("https://relay.example.com/invalid-topic/ws"), {});
  assert.equal(bad.status, 400);
});

test("replays active peer encrypted presence immediately on join and broadcasts leave on close", () => {
  const ctx = new FakeRoomCtx();
  let now = 1_750_000_000_000;
  const room = new ChibiRoomCore(ctx, () => now);

  // Peer A joins and sends an encrypted presence frame
  const wsA = new FakeSocket();
  assert.equal(room.acceptPeer(wsA, "d-peerA00000000001"), true);
  assert.equal(wsA.sent[0].event, "open");
  room.handleMessage(wsA, VALID_WIRE);

  // Peer B joins later -> immediately receives `open` + Peer A's encrypted lastPresence
  const wsB = new FakeSocket();
  assert.equal(room.acceptPeer(wsB, "d-peerB00000000002"), true);
  assert.equal(wsB.sent[0].event, "open");
  assert.equal(wsB.sent[1].event, "message");
  assert.equal(wsB.sent[1].message, VALID_WIRE);

  // HTTP POST from Studio reaches both connected peers
  const postRes = room.handleHttpPost("v1:" + "B".repeat(90));
  assert.equal(postRes.status, 200);
  assert.equal(wsA.sent.at(-1).message, "v1:" + "B".repeat(90));
  assert.equal(wsB.sent.at(-1).message, "v1:" + "B".repeat(90));

  // Peer A disconnects abruptly -> Peer B immediately receives `leave` with Peer A's opaque sid
  ctx.remove(wsA);
  room.handleClose(wsA);
  const leaveEv = wsB.sent.at(-1);
  assert.equal(leaveEv.event, "leave");
  assert.equal(leaveEv.sid, "d-peerA00000000001");
});

test("enforces max 6 peers per room, 4KB cap, and per-socket rate limit", () => {
  const ctx = new FakeRoomCtx();
  let now = 1_750_000_000_000;
  const room = new ChibiRoomCore(ctx, () => now);

  // Fill room to 6 sockets
  const sockets = [];
  for (let i = 0; i < 6; i++) {
    const ws = new FakeSocket();
    assert.equal(room.acceptPeer(ws, `d-peer00000000000${i}`), true);
    sockets.push(ws);
  }
  // 7th peer must be rejected
  const seventh = new FakeSocket();
  assert.equal(room.acceptPeer(seventh, "d-peer000000000007"), false);

  // Oversized HTTP POST must return 413
  assert.equal(room.handleHttpPost("v1:" + "A".repeat(4200)).status, 413);
  // Non-E2EE HTTP POST must return 400
  assert.equal(room.handleHttpPost("hello world").status, 400);

  // Per-socket sliding-window flood (>120 frames in 10s) closes abusive socket with 1008
  const abuser = sockets[0];
  for (let i = 0; i < 125; i++) {
    room.handleMessage(abuser, VALID_WIRE);
  }
  assert.equal(abuser.closed?.code, 1008);
});

test("reconnect replaces stale socket without ghost leave and keeps lastPresence separate from chat", () => {
  const ctx = new FakeRoomCtx();
  let now = 1_750_000_000_000;
  const room = new ChibiRoomCore(ctx, () => now);

  const wsA1 = new FakeSocket();
  const wsB = new FakeSocket();
  assert.equal(room.acceptPeer(wsA1, "d-peerA00000000001"), true);
  assert.equal(room.acceptPeer(wsB, "d-peerB00000000002"), true);
  // Existing peer A receives peer_joined when B arrives
  assert.equal(wsA1.sent.at(-1).event, "peer_joined");

  const presenceWire = "v1:" + "P".repeat(90);
  const chatWire = "v1:" + "C".repeat(90);
  room.handleMessage(wsA1, `P:${presenceWire}`);
  room.handleMessage(wsA1, `M:${chatWire}`);

  // Peer C joins -> receives A's presence (NOT overwritten by ephemeral chat!)
  const wsC = new FakeSocket();
  assert.equal(room.acceptPeer(wsC, "d-peerC00000000003"), true);
  assert.equal(wsC.sent[1].message, presenceWire);

  // Peer A reconnects on wsA2 before wsA1's close event fires
  const wsA2 = new FakeSocket();
  assert.equal(room.acceptPeer(wsA2, "d-peerA00000000001"), true);
  assert.equal(wsA1.closed?.reason, "replaced_by_reconnect");

  const bCountBefore = wsB.sent.length;
  ctx.remove(wsA1);
  room.handleClose(wsA1);
  // B must NOT receive a ghost `leave` because wsA2 is still live!
  assert.equal(wsB.sent.length, bCountBefore);
});

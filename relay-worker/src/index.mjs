/**
 * Chibi Link — Zero-Knowledge E2EE Cloudflare Worker + Hibernating Durable Object Relay.
 *
 * Security & Free-Plan Guarantees:
 * - Zero-Knowledge: only accepts client-encrypted `v1:<base64url>` frames (<= 4096 B).
 * - Zero Storage: uses `ws.serializeAttachment()` in hibernatable RAM (0 SQLite reads/writes).
 * - Zero IP Exposure: peers never see each other's IP addresses; zero PII logging.
 * - Anti-DDoS / Abuse: strict topic hash regex, max 6 sockets/room, per-socket sliding-window rate limit.
 * - Instant 2-way Sync & Zero Ghosts: replays active peers' encrypted `lastPresence` on join,
 *   and broadcasts `{"event":"leave","sid":"..."}` immediately on socket close/error.
 */

const TOPIC_RE = /^chibi-v1-[0-9a-f]{32}$/;
const WIRE_RE = /^v1:[A-Za-z0-9_-]{40,4093}$/;
const SID_RE = /^[A-Za-z0-9_-]{4,32}$/;

const MAX_PEERS_PER_ROOM = 6;
const MAX_WIRE_BYTES = 4096;
const RATE_WINDOW_MS = 10_000;
const RATE_MAX_FRAMES = 120;
const SECURITY_HEADERS = {
  "X-Content-Type-Options": "nosniff",
  "Cache-Control": "no-store",
};

export function validateTopic(topic) {
  return typeof topic === "string" && TOPIC_RE.test(topic);
}

export function validateCiphertext(raw) {
  if (typeof raw !== "string") return false;
  const trimmed = raw.trim();
  if (trimmed.length > MAX_WIRE_BYTES) return false;
  return WIRE_RE.test(trimmed);
}

function sanitizeSid(raw) {
  if (typeof raw !== "string") return "";
  const trimmed = raw.trim();
  return SID_RE.test(trimmed) ? trimmed : "";
}

function makeEnvelope(event, extra, nowMs) {
  const time = Math.floor(nowMs / 1000);
  const id = `${time.toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  return JSON.stringify({ id, event, time, ...extra });
}

/**
 * Pure, testable room coordinator shared by the Cloudflare Durable Object (`ChibiRoom`)
 * and local Node.js unit tests.
 */
export class ChibiRoomCore {
  constructor(ctx, clock = () => Date.now()) {
    this.ctx = ctx;
    this.clock = clock;
  }

  acceptPeer(ws, rawSid) {
    const sid = sanitizeSid(rawSid);
    const existing = this.ctx.getWebSockets();

    // If this same peer sid is reconnecting (e.g. Wi-Fi hiccup / wake from sleep),
    // replace its stale socket quietly instead of counting it twice or firing a ghost leave.
    let replacedSameSid = false;
    const activeOthers = [];
    for (const peer of existing) {
      const att = peer.deserializeAttachment();
      if (sid && att && att.sid === sid) {
        replacedSameSid = true;
        try {
          peer.close(1000, "replaced_by_reconnect");
        } catch {
          // Ignore already-closed socket
        }
      } else {
        activeOthers.push(peer);
      }
    }

    if (activeOthers.length >= MAX_PEERS_PER_ROOM) {
      return false;
    }

    const now = this.clock();
    this.ctx.acceptWebSocket(ws);
    ws.serializeAttachment({
      sid,
      lastPresence: "",
      winStart: now,
      winCount: 0,
    });

    // 1. Tell the client the stream is open and supports duplex WS frames (20:1 Free Plan quota)
    ws.send(makeEnvelope("open", { duplex: true }, now));

    // 2. Immediately replay every active peer's latest encrypted presence so 2-way visibility is instant!
    for (const peer of activeOthers) {
      if (peer === ws) continue;
      const att = peer.deserializeAttachment();
      if (att && typeof att.lastPresence === "string" && validateCiphertext(att.lastPresence)) {
        try {
          ws.send(makeEnvelope("message", { message: att.lastPresence }, now));
        } catch {
          // Ignore closed socket
        }
      }
    }

    // 3. Notify existing peers that a newcomer joined so they can immediately refresh live state/poses
    if (sid && !replacedSameSid && activeOthers.length > 0) {
      this.broadcastEnvelope("peer_joined", { sid }, now, ws);
    }
    return true;
  }

  handleMessage(ws, rawData) {
    if (typeof rawData !== "string") {
      return;
    }
    const now = this.clock();
    const att = ws.deserializeAttachment() || {
      sid: "",
      lastPresence: "",
      winStart: now,
      winCount: 0,
    };

    // Per-socket sliding-window flood protection
    if (now - att.winStart > RATE_WINDOW_MS) {
      att.winStart = now;
      att.winCount = 1;
    } else {
      att.winCount += 1;
      if (att.winCount > RATE_MAX_FRAMES) {
        try {
          ws.close(1008, "rate_limited");
        } catch {
          // Ignore
        }
        return;
      }
    }

    let trimmed = rawData.trim();
    let kindHint = "auto";
    if (trimmed.startsWith("P:")) {
      kindHint = "presence";
      trimmed = trimmed.slice(2).trim();
    } else if (trimmed.startsWith("M:")) {
      kindHint = "ephemeral";
      trimmed = trimmed.slice(2).trim();
    }

    const wire = trimmed;
    if (wire.length > MAX_WIRE_BYTES || !validateCiphertext(wire)) {
      ws.serializeAttachment(att);
      return;
    }

    // Keep latest encrypted presence without letting chat/reactions/preview chunks overwrite it.
    if (
      kindHint === "presence" ||
      (kindHint === "auto" && wire.length <= 768 && (!att.lastPresence || wire.length <= 520))
    ) {
      att.lastPresence = wire;
    }
    ws.serializeAttachment(att);

    this.broadcastEnvelope("message", { message: wire }, now);
  }

  handleHttpPost(rawBody) {
    if (typeof rawBody !== "string") {
      return new Response("invalid_body", { status: 400, headers: SECURITY_HEADERS });
    }
    const wire = rawBody.trim();
    if (wire.length > MAX_WIRE_BYTES) {
      return new Response("payload_too_large", { status: 413, headers: SECURITY_HEADERS });
    }
    if (!validateCiphertext(wire)) {
      return new Response("invalid_ciphertext", { status: 400, headers: SECURITY_HEADERS });
    }
    const now = this.clock();
    const delivered = this.broadcastEnvelope("message", { message: wire }, now);
    return new Response(JSON.stringify({ ok: true, delivered }), {
      status: 200,
      headers: { "Content-Type": "application/json", ...SECURITY_HEADERS },
    });
  }

  handleClose(ws) {
    const att = ws.deserializeAttachment();
    const sid = att && typeof att.sid === "string" ? sanitizeSid(att.sid) : "";
    if (!sid) return;
    // Never emit a false `leave` if this peer already reconnected on a newer live socket!
    for (const other of this.ctx.getWebSockets()) {
      if (other === ws) continue;
      const otherAtt = other.deserializeAttachment();
      if (otherAtt && otherAtt.sid === sid) {
        return;
      }
    }
    const now = this.clock();
    this.broadcastEnvelope("leave", { sid }, now, ws);
  }

  broadcastEnvelope(event, extra, nowMs, excludeWs = null) {
    const frame = makeEnvelope(event, extra, nowMs);
    let delivered = 0;
    for (const sock of this.ctx.getWebSockets()) {
      if (sock === excludeWs) continue;
      try {
        sock.send(frame);
        delivered += 1;
      } catch {
        // Closed or broken socket; Cloudflare runtime will fire webSocketClose/Error
      }
    }
    return delivered;
  }
}

export class ChibiRoom {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
    this.core = new ChibiRoomCore(ctx);
  }

  async fetch(request) {
    const url = new URL(request.url);

    // WebSocket upgrade path: GET /<topic>/ws?sid=<opaque_sid>
    if (request.headers.get("Upgrade")?.toLowerCase() === "websocket") {
      if (this.ctx.getWebSockets().length >= MAX_PEERS_PER_ROOM) {
        return new Response("room_full", { status: 429, headers: SECURITY_HEADERS });
      }
      const pair = new WebSocketPair();
      const [client, server] = Object.values(pair);
      const sid = url.searchParams.get("sid") || "";
      if (!this.core.acceptPeer(server, sid)) {
        return new Response("room_full", { status: 429, headers: SECURITY_HEADERS });
      }
      return new Response(null, { status: 101, webSocket: client });
    }

    // One-shot encrypted publish: POST /<topic>
    if (request.method === "POST") {
      const contentLen = Number(request.headers.get("Content-Length") || "0");
      if (Number.isFinite(contentLen) && contentLen > MAX_WIRE_BYTES + 64) {
        return new Response("payload_too_large", { status: 413, headers: SECURITY_HEADERS });
      }
      const body = await request.text();
      return this.core.handleHttpPost(body);
    }

    return new Response("method_not_allowed", { status: 405, headers: SECURITY_HEADERS });
  }

  webSocketMessage(ws, message) {
    if (typeof message === "string") {
      this.core.handleMessage(ws, message);
    }
  }

  webSocketClose(ws) {
    this.core.handleClose(ws);
  }

  webSocketError(ws) {
    this.core.handleClose(ws);
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const segments = url.pathname.split("/").filter(Boolean);

    if (segments.length === 1 && segments[0] === "health") {
      return new Response(JSON.stringify({ ok: true, engine: "chibi-link-cf-v1" }), {
        status: 200,
        headers: { "Content-Type": "application/json", ...SECURITY_HEADERS },
      });
    }

    // Supported paths:
    // - GET  /<topic>/ws[?sid=...]
    // - POST /<topic>
    const topic = segments[0] || "";
    if (!validateTopic(topic)) {
      return new Response("invalid_topic", { status: 400, headers: SECURITY_HEADERS });
    }

    const isWsPath = segments.length === 2 && segments[1] === "ws" && request.method === "GET";
    const isPostPath = segments.length === 1 && request.method === "POST";
    if (!isWsPath && !isPostPath) {
      return new Response("not_found", { status: 404, headers: SECURITY_HEADERS });
    }

    if (!env?.CHIBI_ROOMS) {
      return new Response("relay_unconfigured", { status: 503, headers: SECURITY_HEADERS });
    }

    const id = env.CHIBI_ROOMS.idFromName(topic);
    const stub = env.CHIBI_ROOMS.get(id);
    return stub.fetch(request);
  },
};

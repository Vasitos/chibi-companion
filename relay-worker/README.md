# Chibi Link — Cloudflare Workers Zero-Knowledge E2EE Relay

Ultra-lightweight, free-tier Cloudflare Worker + Hibernating Durable Objects relay for **Chibi Link**.

## Why Cloudflare Workers + Hibernating Durable Objects?
- **Free Plan compatible (`$0/month`)**: Uses `new_sqlite_classes` with **0 SQLite reads/writes** (`ws.serializeAttachment()` stores each peer's latest encrypted presence frame in hibernatable memory).
- **Many isolated rooms simultaneously**: Each hashed pairing topic (`chibi-v1-<32 hex>`) maps to its own isolated Durable Object (`env.CHIBI_ROOMS.getByName(topic)`).
- **20:1 WebSocket quota + 0 GB-s idle compute**: Supports ~5,000–8,000 daily active users (~2,500+ concurrent rooms) inside Cloudflare's Free Plan (`100,000` DO requests/day, `0` cost for outgoing messages & pings).
- **Zero-Knowledge Security & Anti-DDoS**:
  - Client-side `ChaCha20-Poly1305` (AEAD) E2EE — Cloudflare never sees plaintext, nicknames, activities, or private chibi sprites.
  - Peer home IPs are never exposed to other users.
  - Strict topic hash validation, max `6` sockets/room, max `4,096` B/frame, per-socket sliding-window flood limit (`30` frames / `10s`), and `observability: false` (zero payload logging).
- **Zero one-way visibility & zero ghost peers**:
  - New joiners immediately receive active peers' latest encrypted presence on `open`.
  - Abrupt disconnects immediately broadcast `{"event":"leave","sid":"..."}` via `webSocketClose()`.

## Local Tests & Deployment

```bash
cd relay-worker
npm test

# Deploy to your Cloudflare account (Free Plan works out of the box):
npx wrangler login
npx wrangler deploy
```

Once deployed, copy your Worker URL (`https://chibi-link-relay.<your-subdomain>.workers.dev`) into **Chibi Studio → Chibi Link → Opciones avanzadas → Servidor de retransmisión** (or set it as `DEFAULT_RELAY_URL` in `src/chibi_link.rs`).

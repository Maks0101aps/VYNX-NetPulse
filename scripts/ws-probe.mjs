// Minimal native WebSocket probe: real upgrade and server close frames, no browser cookie jar.
import net from "node:net";
import { randomBytes } from "node:crypto";
export async function openStream(port, headers = {}) {
  const socket = net.connect(port, "127.0.0.1");
  let buffer = Buffer.alloc(0),
    upgraded = false;
  let readyResolve, readyReject, closeResolve;
  const ready = new Promise((resolve, reject) => {
    readyResolve = resolve;
    readyReject = reject;
  });
  const closed = new Promise((resolve) => {
    closeResolve = resolve;
  });
  const timeout = setTimeout(() => {
    readyReject(Error("WebSocket upgrade timeout"));
    socket.destroy();
  }, 5000);
  socket.on("error", (error) => {
    clearTimeout(timeout);
    readyReject(error);
    closeResolve(null);
  });
  socket.on("close", () => {
    clearTimeout(timeout);
    closeResolve(null);
  });
  socket.on("connect", () =>
    socket.write(
      `GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: ${randomBytes(16).toString("base64")}\r\n${Object.entries(
        headers,
      )
        .map(([k, v]) => `${k}: ${v}\r\n`)
        .join("")}\r\n`,
    ),
  );
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    if (!upgraded) {
      const end = buffer.indexOf("\r\n\r\n");
      if (end < 0) return;
      if (!buffer.subarray(0, end).toString().startsWith("HTTP/1.1 101")) {
        readyReject(Error("WebSocket upgrade denied"));
        socket.destroy();
        return;
      }
      buffer = buffer.subarray(end + 4);
      upgraded = true;
      clearTimeout(timeout);
      readyResolve();
    }
    while (buffer.length >= 2) {
      let length = buffer[1] & 127,
        offset = 2;
      if (length === 126) {
        if (buffer.length < 4) return;
        length = buffer.readUInt16BE(2);
        offset = 4;
      } else if (length === 127) {
        if (buffer.length < 10) return;
        const big = buffer.readBigUInt64BE(2);
        if (big > 1_048_576n) {
          socket.destroy();
          return;
        }
        length = Number(big);
        offset = 10;
      }
      if (buffer.length < offset + length) return;
      if ((buffer[0] & 15) === 8) {
        closeResolve(length >= 2 ? buffer.readUInt16BE(offset) : 1005);
        socket.destroy();
        return;
      }
      buffer = buffer.subarray(offset + length);
    }
  });
  await ready;
  return { closed, destroy: () => socket.destroy() };
}
export async function revokedStream(probe) {
  let timer;
  try {
    return await Promise.race([
      probe.closed,
      new Promise((_, reject) => {
        timer = setTimeout(
          () => reject(Error("Revoked WebSocket remained open")),
          6000,
        );
      }),
    ]);
  } finally {
    clearTimeout(timer);
    probe.destroy();
  }
}

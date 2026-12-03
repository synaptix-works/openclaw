import assert from 'node:assert/strict';
import test from 'node:test';
import http from 'node:http';
import { spawn } from 'node:child_process';
import http2 from 'node:http2';
import net from 'node:net';
import { readFileSync } from 'node:fs';
import { fetchWithProxy, connectHttp2 } from './src/gateway/outbound-proxy.mjs';

test('proxy TLS verifies the target IP for HTTPS and HTTP/2', async () => {
  // Public, synthetic localhost-only test credentials; never use in production.
  const cert = readFileSync(new URL('./test-fixtures/localhost-cert.pem', import.meta.url));
  const key = readFileSync(new URL('./test-fixtures/localhost-key.pem', import.meta.url));
  const server = http2.createSecureServer({ cert, key, allowHTTP1: true });
  server.on('request', (req, res) => {
    if (req.url === '/empty') { res.writeHead(205); res.end(); return; }
    if (req.url === '/stall') { res.writeHead(200); res.flushHeaders(); return; }
    if (req.url === '/redirect') { res.writeHead(302, { Location: '/never' }); res.end(); return; }
    res.end('verified');
  });
  const proxy = http.createServer();
  const sockets = new Set();
  for (const listener of [server, proxy]) listener.on('connection', socket => {
    sockets.add(socket); socket.on('close', () => sockets.delete(socket));
  });
  let connects = 0;
  proxy.on('connect', (req, client, head) => {
    connects++;
    const port = Number(req.url.split(':').at(-1));
    const upstream = net.connect(port, '127.0.0.1', () => {
      client.write('HTTP/1.1 200 Connection Established\r\n\r\n');
      if (head.length) upstream.write(head);
      upstream.pipe(client); client.pipe(upstream);
    });
    client.on('error', () => upstream.destroy());
    upstream.on('error', () => client.destroy());
    client.on('close', () => upstream.destroy());
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  await new Promise(resolve => proxy.listen(0, '127.0.0.1', resolve));
  const env = { HTTPS_PROXY: `http://127.0.0.1:${proxy.address().port}` };
  const origin = `https://127.0.0.1:${server.address().port}`;
  try {
    const response = await fetchWithProxy(origin, { signal: AbortSignal.timeout(5000) }, { env, tlsOptions: { ca: cert } });
    assert.equal(await response.text(), 'verified');
    const session = connectHttp2(origin, { ca: cert }, { env });
    try {
      const body = await new Promise((resolve, reject) => {
        session.on('error', reject);
        const req = session.request({ ':path': '/' });
        req.setTimeout(5000, () => req.destroy(new Error('HTTP/2 test timeout')));
        let text = '';
        req.setEncoding('utf8'); req.on('data', chunk => { text += chunk; });
        req.on('error', reject); req.on('end', () => resolve(text)); req.end();
      });
      assert.equal(body, 'verified');
    } finally { session.destroy(); }
    assert.equal(connects, 2);
    const empty = await fetchWithProxy(`${origin}/empty`, {}, { env, tlsOptions: { ca: cert } });
    assert.equal(empty.status, 205);
    assert.equal(await empty.text(), '');
    const controller = new AbortController();
    const stalled = await fetchWithProxy(`${origin}/stall`, { signal: controller.signal }, { env, tlsOptions: { ca: cert } });
    controller.abort();
    await assert.rejects(stalled.text());
    await assert.rejects(fetchWithProxy(`${origin}/redirect`, {}, { env, tlsOptions: { ca: cert } }), /redirect/i);
  } finally {
    for (const socket of sockets) socket.destroy();
    server.closeAllConnections?.();
    await Promise.all([new Promise(resolve => proxy.close(resolve)), new Promise(resolve => server.close(resolve))]);
  }
});

test('a rejected local proxy rejects the fetch without bypass or host crash', async () => {
  let connects = 0;
  const proxy = http.createServer();
  proxy.on('connect', (_req, socket) => {
    connects++;
    socket.end('HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n');
  });
  await new Promise(resolve => proxy.listen(0, '127.0.0.1', resolve));
  try {
    const moduleUrl = new URL('./src/gateway/outbound-proxy.mjs', import.meta.url).href;
    const script = `import { fetchWithProxy } from ${JSON.stringify(moduleUrl)};
      try {
        await fetchWithProxy('https://127.0.0.1:1/test', {signal: AbortSignal.timeout(3000)},
          {env: {HTTPS_PROXY: 'http://127.0.0.1:${proxy.address().port}'}});
        process.exitCode = 2;
      } catch (error) {
        if (!/proxy/i.test(error.message)) { console.error(error.message); process.exitCode = 3; }
      }`;
    const result = await new Promise((resolve, reject) => {
      const child = spawn(process.execPath, ['--input-type=module', '-e', script], { windowsHide: true });
      let stderr = '';
      child.stderr.on('data', chunk => { stderr += chunk; });
      child.on('error', reject);
      child.on('exit', code => resolve({ code, stderr }));
    });
    assert.equal(connects, 1, 'request must reach the configured proxy');
    assert.equal(result.code, 0, result.stderr);
  } finally {
    await new Promise(resolve => proxy.close(resolve));
  }
});

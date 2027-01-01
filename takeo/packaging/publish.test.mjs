// node --test packaging/publish.test.mjs
//
// Against a small imitation of GitHub, which looks at what an installed Takeo would find after every single change.

import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, sign as ed25519 } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { after, beforeEach, test } from 'node:test';

import { changes, publish, verify } from './publish.mjs';

const INSTALLERS = ['Takeo-macos-arm64.dmg', 'Takeo-windows-x64-setup.exe'];
const updates = (v) => [`Takeo-${v}-macos-arm64.app.tar.gz`, `Takeo-${v}-windows-x64-setup.exe`];

/** A minisign key: the text of the public one, and how it signs. */
function newKey() {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const id = Buffer.from('takeo-id');
  const raw = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  const line = (...parts) => Buffer.concat(parts).toString('base64');
  return {
    text: `untrusted comment: test\n${line(Buffer.from('Ed'), id, raw)}\n`,
    sign(data, comment) {
      const s = ed25519(null, createHash('blake2b512').update(data).digest(), privateKey);
      const whole = ed25519(null, Buffer.concat([s, Buffer.from(comment)]), privateKey);
      const signature = line(Buffer.from('ED'), id, s);
      return `untrusted comment: test\n${signature}\ntrusted comment: ${comment}\n${line(whole)}\n`;
    },
  };
}
const key = newKey();
const signAs =
  (k, name) =>
  (file) =>
    k.sign(readFileSync(file), `timestamp:1\tfile:${name ?? path.basename(file)}`);

const dir = mkdtempSync(path.join(tmpdir(), 'takeo-publish-'));
let release;
let tag;
let requests;
/** What to do with a request instead of answering it. */
let trouble;
let nextId = 1;

const list = () => {
  const found = release?.assets.find((a) => a.name === 'takeo-latest.json');
  return found && JSON.parse(found.data);
};
/** The promise to who is installed: what the list says is there, whole, and signed for that version. */
function check() {
  const l = list();
  if (!l) return;
  assert.equal(l.product, 'takeo');
  for (const [i, system] of ['macos-arm64', 'windows-x64'].entries()) {
    const name = updates(l.version)[i];
    const a = release.assets.find((a) => a.name === name);
    assert.ok(a, `the list has ${l.version}, but ${name} is not there`);
    const { bytes, sha256, signature } = l.files[system];
    assert.equal(bytes, a.data.length);
    assert.equal(sha256, createHash('sha256').update(a.data).digest('hex'));
    verify(a.data, name, signature, key.text);
  }
}

const server = createServer(async (req, res) => {
  const chunks = [];
  for await (const c of req) chunks.push(c);
  const data = Buffer.concat(chunks);
  const url = new URL(req.url, 'http://x');
  const at = `${req.method} ${url.pathname.replace('/repos/o/r', '')}`;
  requests.push(at);
  const answer = (status, body) => res.writeHead(status).end(Buffer.isBuffer(body) ? body : JSON.stringify(body));
  assert.equal(req.headers.authorization, 'Bearer secret');
  const id = Number(at.match(/\/assets\/(\d+)$/)?.[1]);
  const asset = release?.assets.find((a) => a.id === id);
  const shown = () => ({ ...release, assets: release.assets.map(({ data, ...a }) => a) });
  const half = () => release.assets.push({ id: nextId++, name: url.searchParams.get('name'), data: data.subarray(1) });
  const status = trouble(at, half);
  if (status) return answer(status, { message: 'trouble' });

  if (at === 'GET /releases/tags/takeo-continuous') return release ? answer(200, shown()) : answer(404, {});
  if (at === 'POST /releases') {
    const { tag_name, target_commitish, ...about } = JSON.parse(data);
    assert.equal(tag_name, 'takeo-continuous');
    const uploads = `http://127.0.0.1:${server.address().port}/uploads{?name,label}`;
    release = { id: 7, upload_url: uploads, assets: [], ...about };
    tag = target_commitish;
    return answer(201, shown());
  }
  if (at === 'PATCH /releases/7') {
    Object.assign(release, JSON.parse(data));
    return answer(200, shown());
  }
  if (at === 'PATCH /git/refs/tags/takeo-continuous') {
    tag = JSON.parse(data).sha;
    return answer(200, {});
  }
  if (at === 'GET /releases/7/assets') return answer(200, shown().assets);
  if (at === 'POST /uploads') {
    const name = url.searchParams.get('name');
    if (release.assets.some((a) => a.name === name)) return answer(422, { errors: [{ code: 'already_exists' }] });
    release.assets.push({ id: nextId, name, data });
    return answer(201, { id: nextId++, name });
  }
  if (at === `GET /releases/assets/${id}` && asset) {
    assert.equal(req.headers.accept, 'application/octet-stream');
    return answer(200, asset.data);
  }
  if (at === `DELETE /releases/assets/${id}` && asset) {
    release.assets = release.assets.filter((a) => a !== asset);
    check();
    return res.writeHead(204).end();
  }
  if (at === `PATCH /releases/assets/${id}` && asset) {
    const { name } = JSON.parse(data);
    if (release.assets.some((a) => a.name === name)) return answer(422, { errors: [{ code: 'already_exists' }] });
    asset.name = name;
    check();
    return answer(200, {});
  }
  if (at.startsWith('DELETE')) return answer(404, {});
  assert.fail(`not in the imitation: ${at}`);
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
after(() => {
  server.close();
  rmSync(dir, { recursive: true });
});
beforeEach(() => {
  release = undefined;
  requests = [];
  trouble = () => undefined;
});

function make(version) {
  for (const end of ['macos-arm64.app.tar.gz', 'macos-arm64.dmg', 'windows-x64-setup.exe']) {
    writeFileSync(path.join(dir, `Takeo-${version}-${end}`), `${end} of ${version}, again ${Math.random()}`);
  }
}
const out = (version, more) => {
  make(version);
  const api = `http://127.0.0.1:${server.address().port}`;
  const sha = `${version}-commit`;
  const env = { GITHUB_TOKEN: 'secret', GITHUB_REPOSITORY: 'o/r', GITHUB_SHA: sha, GITHUB_API_URL: api };
  return publish({ version, dir, env, key: key.text, sign: signAs(key), log: () => {}, pause: 1, ...more });
};
const names = () => release.assets.map((a) => a.name).sort();

test('the first one makes the release, the next ones change it', async () => {
  await out('0.1.9');
  assert.deepEqual(names(), [...updates('0.1.9'), ...INSTALLERS, 'takeo-latest.json'].sort());
  assert.deepEqual([release.make_latest, release.draft, release.prerelease], ['false', false, false]);
  await out('0.1.10');
  assert.equal(list().version, '0.1.10');
  assert.equal(tag, '0.1.10-commit');
  assert.equal(release.name, 'Takeo 0.1.10');
  assert.deepEqual(list().notes, changes(readFileSync(new URL('../CHANGELOG.md', import.meta.url), 'utf8')));
  // The one before is still there for who has just read the list, and no other.
  assert.deepEqual(names(), [...updates('0.1.9'), ...updates('0.1.10'), ...INSTALLERS, 'takeo-latest.json'].sort());
  await out('0.1.12');
  assert.deepEqual(names(), [...updates('0.1.10'), ...updates('0.1.12'), ...INSTALLERS, 'takeo-latest.json'].sort());
  for (const [i, name] of INSTALLERS.entries()) {
    const file = ['macos-arm64.dmg', 'windows-x64-setup.exe'][i];
    const data = release.assets.find((a) => a.name === name).data;
    assert.ok(data.equals(readFileSync(path.join(dir, `Takeo-0.1.12-${file}`))));
  }
});

test('an older one never takes the place of a newer one', async () => {
  await out('0.1.10');
  requests = [];
  for (const version of ['0.1.9', '0.1.10']) await out(version);
  assert.ok(requests.length > 0 && requests.every((r) => r.startsWith('GET')), `${requests}`);
});

test('nothing goes out without the right signature', async () => {
  const stranger = newKey();
  const cases = [
    { sign: signAs(stranger) },
    { sign: signAs(key, updates('0.1.8')[0]) },
    { sign: () => '' },
    // The real way to sign, without the secret.
    { sign: undefined },
  ];
  for (const more of cases) await assert.rejects(out('0.1.9', more), /signature|signed as|missing/);
  assert.deepEqual(requests, []);
});

test('a file that is missing, another version or no changes stop it before anything', async () => {
  await assert.rejects(out('0.1.9', { dir: path.join(dir, 'none') }), /ENOENT/);
  for (const version of [undefined, '', '1', '0.1.9-beta', '../0.1.9']) {
    await assert.rejects(out('0.1.9', { version }), /not a version/);
  }
  assert.throws(() => changes('# T\n\n## Today\n\n- um\n'), /both languages/);
  assert.deepEqual(requests, []);
});

test('bad moments of the server pass', async () => {
  await out('0.1.9');
  const seen = new Map();
  trouble = (at, half) => {
    const times = (seen.get(at) ?? 0) + 1;
    seen.set(at, times);
    // An upload that breaks leaves something with its name, and a file that was removed is gone.
    if (times === 1 && at === 'POST /uploads') half();
    if (at.startsWith('DELETE')) release.assets = release.assets.filter((a) => !at.endsWith(`/${a.id}`));
    return times < 3 ? 502 : undefined;
  };
  await out('0.1.10');
  assert.equal(list().version, '0.1.10');
  check();
  trouble = () => 502;
  await assert.rejects(out('0.1.11'), /502/);
});

test('it can stop anywhere, and the next one repairs it', async () => {
  for (let steps = 0; ; steps += 1) {
    release = undefined;
    trouble = () => undefined;
    await out('0.1.9');
    let left = steps;
    trouble = (at) => (at.startsWith('GET') || left-- > 0 ? undefined : 400);
    const stopped = await out('0.1.10').then(
      () => false,
      () => true,
    );
    check();
    if (!stopped) return assert.ok(steps > 10, `only ${steps} changes`);
    trouble = () => undefined;
    // The same one again, or the next.
    const version = steps % 2 ? '0.1.10' : '0.1.11';
    await out(version);
    check();
    assert.equal(list().version, version);
    assert.ok(!names().some((n) => n.endsWith('.new')), `${names()}`);
  }
});

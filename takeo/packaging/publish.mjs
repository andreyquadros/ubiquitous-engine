#!/usr/bin/env node
// Publishes a version of Takeo in the release that people download it from and that installed copies update from:
//
//   node packaging/publish.mjs 0.1.42 [folder with what the bundle scripts made; dist if not given]
//
// Needs TAURI_SIGNING_PRIVATE_KEY and its _PASSWORD, GITHUB_TOKEN, GITHUB_REPOSITORY and GITHUB_SHA.
//
// Nothing goes out without a signature that packaging/updates.pub, the key inside of every Takeo, accepts. The files
// that Takeo updates from have the version in their names, and the list of the newest ones changes last: whoever reads
// it, at any moment of this, finds the files it talks about. The names of the installers for people never change.
//
// Node 20 or newer, without dependencies.

import { execFileSync } from 'node:child_process';
import { createHash, createPublicKey, verify as ed25519 } from 'node:crypto';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const TAG = 'takeo-continuous';
const LIST = 'takeo-latest.json';
/** The version that the other products of this repository use. */
const SIGNER = '@tauri-apps/cli@2.11.4';
/** What each system updates from: takeo-update/src/lib.rs makes the same names. */
const UPDATES = { 'macos-arm64': '.app.tar.gz', 'windows-x64': '-setup.exe' };
/** What people download. */
const INSTALLERS = ['macos-arm64.dmg', 'windows-x64-setup.exe'];
const VERSIONED = /^Takeo-(\d+\.\d+\.\d+)-/;

/** The newest section of the changes, in the two languages: the same that takeo-app/src/update.rs reads. */
export function changes(file) {
  const section = file.split(/^## .*$/m)[1] ?? '';
  const [pt, en] = section.split(/^### English$/m).map((part) => part.split(/\r?\n/).filter(Boolean).join('\n'));
  if (!pt || !en) throw new Error('CHANGELOG.md: the first section needs both languages');
  return { pt, en };
}

/** What Takeo does before it installs: who signed the file, and as what. Throws when it would refuse it. */
export function verify(data, name, signature, key) {
  const [, id] = key.split('\n').map((line) => Buffer.from(line, 'base64'));
  const [, line = '', said = '', whole = ''] = signature.split('\n');
  const mine = Buffer.from(line, 'base64');
  const comment = said.replace(/^trusted comment: /, '');
  const der = Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), id.subarray(10)]);
  const pub = createPublicKey({ key: der, format: 'der', type: 'spki' });
  const good =
    mine.subarray(0, 2).toString() === 'ED' &&
    mine.subarray(2, 10).equals(id.subarray(2, 10)) &&
    ed25519(null, createHash('blake2b512').update(data).digest(), pub, mine.subarray(10)) &&
    ed25519(null, Buffer.concat([mine.subarray(10), Buffer.from(comment)]), pub, Buffer.from(whole, 'base64'));
  if (!good) throw new Error(`${name}: this is not a signature of the key that Takeo knows`);
  if (!comment.split('\t').includes(`file:${name}`)) throw new Error(`${name}: signed as "${comment}"`);
}

/** The tool leaves the text of the signature next to the file, in base64. */
function signWithTauri(file, { GITHUB_TOKEN, ...env }) {
  if (!env.TAURI_SIGNING_PRIVATE_KEY) throw new Error('TAURI_SIGNING_PRIVATE_KEY is missing: nothing is published');
  execFileSync('npx', ['--yes', SIGNER, 'signer', 'sign', file], { env, stdio: ['ignore', 'ignore', 'inherit'] });
  return Buffer.from(readFileSync(`${file}.sig`, 'utf8'), 'base64').toString();
}

/** One request. The error has `passes` when it may be only a bad moment of the server or of the network. */
async function request(token, method, url, body, accept = 'application/vnd.github+json') {
  const headers = { Authorization: `Bearer ${token}`, Accept: accept, 'X-GitHub-Api-Version': '2022-11-28' };
  const file = Buffer.isBuffer(body);
  if (body) headers['Content-Type'] = file ? 'application/octet-stream' : 'application/json';
  let status = 0;
  let text;
  try {
    const r = await fetch(url, { method, headers, body: file ? body : JSON.stringify(body) });
    text = await r.text();
    if (r.ok) return text;
    status = r.status;
  } catch (e) {
    text = `${e.message} ${e.cause ?? ''}`;
  }
  const error = new Error(`${method} ${url}: ${status} ${text.slice(0, 500)}`);
  throw Object.assign(error, { status, passes: status === 0 || status >= 500 });
}

export async function publish({ version, dir, env, key, sign = signWithTauri, log = console.log, pause = 2000 }) {
  if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) throw new Error(`not a version: ${version}`);
  const { GITHUB_TOKEN: token, GITHUB_REPOSITORY: repository, GITHUB_SHA: sha } = env;
  if (!token || !repository || !sha) throw new Error('GITHUB_TOKEN, GITHUB_REPOSITORY or GITHUB_SHA is missing');

  // Everything that can go wrong here goes wrong before anything changes there.
  const notes = changes(readFileSync(path.join(HERE, '../CHANGELOG.md'), 'utf8'));
  const files = {};
  const uploads = INSTALLERS.map((end) => [`Takeo-${end}`, readFileSync(path.join(dir, `Takeo-${version}-${end}`))]);
  for (const [system, end] of Object.entries(UPDATES)) {
    const name = `Takeo-${version}-${system}${end}`;
    const data = readFileSync(path.join(dir, name));
    const signature = sign(path.join(dir, name), env);
    verify(data, name, signature, key);
    files[system] = { bytes: data.length, sha256: createHash('sha256').update(data).digest('hex'), signature };
    uploads.push([name, data]);
  }
  const date = new Date().toISOString().slice(0, 10);
  const list = { schema: 1, product: 'takeo', version, commit: sha.slice(0, 7), date, notes, files };

  const again = async (what) => {
    for (let attempt = 1; ; attempt += 1) {
      try {
        return await what();
      } catch (e) {
        if (attempt === 4 || !e.passes) throw e;
        log(`  again: ${e.message}`);
        await new Promise((done) => setTimeout(done, pause * attempt));
      }
    }
  };
  const repo = `${env.GITHUB_API_URL ?? 'https://api.github.com'}/repos/${repository}`;
  const api = async (method, at, body) =>
    JSON.parse((await again(() => request(token, method, repo + at, body))) || null);

  const missing = (e) => {
    if (e.status !== 404) throw e;
  };
  const there = await api('GET', `/releases/tags/${TAG}`).catch(missing);
  const before = there && (await published(there));
  if (before && !isNewer(version, before)) {
    // Another branch was faster, or this run was started again.
    return log(`${version} stays out: ${before} is already there`);
  }
  const about = {
    name: `Takeo ${version}`,
    body: page(repository, notes),
    target_commitish: sha,
    draft: false,
    prerelease: false,
    // That one is of another product.
    make_latest: 'false',
  };
  const release = there ?? (await api('POST', '/releases', { tag_name: TAG, ...about }));

  const assets = () => api('GET', `/releases/${release.id}/assets?per_page=100`);
  const remove = async (unwanted) => {
    for (const { id } of (await assets()).filter((a) => unwanted(a.name))) {
      // It may be gone already, when only the answer got lost.
      await api('DELETE', `/releases/assets/${id}`).catch(missing);
    }
  };
  /** With another name until it is whole, so that the one before is there almost until the end. */
  const put = async (name, data) => {
    const url = `${release.upload_url.replace(/\{.*/, '')}?name=${name}.new`;
    const { id } = await again(async () => {
      // What an interrupted upload leaves keeps the name.
      await remove((n) => n === `${name}.new`);
      return JSON.parse(await request(token, 'POST', url, data));
    });
    await remove((n) => n === name);
    await api('PATCH', `/releases/assets/${id}`, { name });
    log(`  ${name} (${data.length} bytes)`);
  };
  for (const [name, data] of uploads) await put(name, data);
  await api('PATCH', `/git/refs/tags/${TAG}`, { sha, force: true });
  await api('PATCH', `/releases/${release.id}`, about);
  await put(LIST, Buffer.from(`${JSON.stringify(list, null, 2)}\n`));
  // The version before stays for a while: somebody may have read the list a moment ago.
  await remove((n) => ![version, before, undefined].includes(n.match(VERSIONED)?.[1]));
  log(`Takeo ${version} is out: https://github.com/${repository}/releases/tag/${TAG}`);

  /** The version of the list that is there. */
  async function published({ assets }) {
    const old = assets.find((a) => a.name === LIST);
    if (!old) return undefined;
    const url = `${repo}/releases/assets/${old.id}`;
    const text = await again(() => request(token, 'GET', url, undefined, 'application/octet-stream'));
    try {
      return JSON.parse(text).version;
    } catch {
      return log('  the list that is there cannot be read: it is replaced');
    }
  }
}
const isNewer = (a, b) => a.localeCompare(b, 'en', { numeric: true }) > 0;

function page(repository, { pt, en }) {
  const at = `https://github.com/${repository}/releases/download/${TAG}`;
  return `O Takeo grava a tela, a câmera e a voz, e entrega o vídeo editado.

- [Baixar para Mac](${at}/Takeo-macos-arm64.dmg) (Apple Silicon, macOS 13 ou mais novo)
- [Baixar para Windows](${at}/Takeo-windows-x64-setup.exe) (64 bits)

Quem já tem o Takeo não precisa baixar de novo: ele se atualiza sozinho, com os outros arquivos desta página.

### O que mudou

${pt}

### What changed

${en}
`;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [version, dir = 'dist'] = process.argv.slice(2);
  const key = readFileSync(path.join(HERE, 'updates.pub'), 'utf8');
  await publish({ version, dir: path.resolve(dir), env: process.env, key }).catch((e) => {
    console.error(`::error title=Takeo was not published::${e.message}`);
    process.exit(1);
  });
}

// Signs a release of the VRChat bridge add-on: the manifest of each package and the release's policy, as the app and the server
// check them (the public repository's crates/orbiters-addon/src/package/documents.rs; the server's
// backend/src/services/n4n0/bridgeAddon/). Run offline, on the computer that holds the private key; nothing is sent anywhere.
//
//   node bridge/scripts/sign-release.mjs --env dev|prod --key <private key .pem> --out <folder>
//        --version 1.0.0 --sequence 1 --epoch 1 [--generation 1] [--days 60] [--tag <release tag>]
//        --exe <orbiters-bridge.exe> --notices <THIRD-PARTY.txt> [--commit <40 hex>] [--protocol 1[-2]]
//        [--also <earlier release folder>]   a policy that goes on allowing the packages of that release too
//
// It writes into --out: the program and the notices under their names, `<tag>.windows-x64.<env>.manifest.json` and
// `<tag>.<env>.policy.json`, then checks both signatures with the key's public half and prints the key id, the package digest and
// the files' SHA-256 (never the key). Those files are what a GitHub release of Orbiters-cc/Orbiters-N4N0-Bridge holds, and what
// the server's scripts/publish-bridge-addon.mjs publishes.
import { createHash, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync, existsSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { parseArgs } from 'node:util';

const PRODUCT = 'n4n0-bridge-addon';
const MANIFEST_PREFIX = 'orbiters/n4n0-bridge-addon/manifest/v1\n';
const POLICY_PREFIX = 'orbiters/n4n0-bridge-addon/policy/v1\n';
// The desktop's own release key (crates/orbiters-update/update-key.pub): never an add-on key, the app and the server refuse it.
const REFUSED = new Set(['d3BVir4NfVL2lYsZcxzMoHr55p98WtCeGycc9UI40zo=']);
const DAY = 86400000;

const fail = (message) => { console.error(`sign-release: ${message}`); process.exit(2); };
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const utc = (ms) => new Date(ms).toISOString().replace(/\.\d+Z$/, 'Z');

const { values: o } = parseArgs({ options: {
    env: { type: 'string' }, key: { type: 'string' }, out: { type: 'string' }, version: { type: 'string' }, sequence: { type: 'string' },
    epoch: { type: 'string' }, generation: { type: 'string', default: '1' }, days: { type: 'string', default: '60' }, tag: { type: 'string' },
    exe: { type: 'string' }, notices: { type: 'string' }, commit: { type: 'string' }, protocol: { type: 'string', default: '1' },
    also: { type: 'string', multiple: true, default: [] }, notes: { type: 'string' },
} });
if (!['dev', 'prod'].includes(o.env)) fail('--env dev|prod');
for (const name of ['key', 'out', 'version', 'sequence', 'epoch', 'exe', 'notices']) if (!o[name]) fail(`--${name} is needed`);
if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$/.test(o.version)) fail('--version is a plain semantic version');
const int = (name, least = 1) => { const n = Number(o[name]); if (!Number.isInteger(n) || n < least || n > 2 ** 31 - 1) fail(`--${name} is a whole number from ${least}`); return n; };
const [sequence, epoch, generation, days] = [int('sequence'), int('epoch'), int('generation'), int('days')];
if (days > 90) fail('a policy lasts 90 days at most');
const [min, max = min] = o.protocol.split('-').map(Number);
if (!(Number.isInteger(min) && Number.isInteger(max) && min >= 1 && max >= min)) fail('--protocol is N or N-M');
const tag = o.tag || `v${o.version}`;
if (!/^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$/.test(tag)) fail('--tag: letters, digits, . _ -');
let commit = o.commit;
if (!commit) {
    try { commit = execFileSync('git', ['-C', path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')), 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(); } catch { fail('--commit is needed outside a checkout'); }
}
if (!/^[0-9a-f]{40}$/.test(commit)) fail('--commit is 40 lower-case hex');

// The key: read here, used here, never printed or copied.
const privateKey = createPrivateKey(readFileSync(o.key));
if (privateKey.asymmetricKeyType !== 'ed25519') fail('the key is not an Ed25519 key');
const raw = Buffer.from(createPublicKey(privateKey).export({ format: 'jwk' }).x, 'base64url');
const publicBase64 = raw.toString('base64');
if (REFUSED.has(publicBase64)) fail('that is the desktop release key, never an add-on key');
const keyId = sha256(raw).slice(0, 16);
const publicKey = createPublicKey(privateKey);

const envelope = (name, prefix, text) => {
    const signature = sign(null, Buffer.from(prefix + text, 'utf8'), privateKey);
    if (!verify(null, Buffer.from(prefix + text, 'utf8'), publicKey, signature)) fail('a signature did not verify');
    return Buffer.from(JSON.stringify({ [name]: text, keyId, signature: signature.toString('base64') }));
};

mkdirSync(o.out, { recursive: true });
const place = (source, name, role) => {
    const bytes = readFileSync(source);
    if (!bytes.length) fail(`${source} is empty`);
    copyFileSync(source, path.join(o.out, name));
    return { name, role, size: bytes.length, sha256: sha256(bytes) };
};
const files = [place(o.exe, 'orbiters-bridge.exe', 'program'), place(o.notices, 'THIRD-PARTY.txt', 'notices')];

const now = Date.now();
const manifest = { schema: 1, purpose: 'n4n0-bridge-addon-manifest', product: PRODUCT, environment: o.env, platform: 'windows-x64', version: o.version, sequence,
    released: utc(now), commit, hostProtocol: { min, max }, files, entry: 'orbiters-bridge.exe', ...(o.notes ? { notes: o.notes } : {}) };
const manifestBytes = envelope('addon', MANIFEST_PREFIX, JSON.stringify(manifest));
const digest = sha256(JSON.parse(manifestBytes).addon);
writeFileSync(path.join(o.out, `${tag}.windows-x64.${o.env}.manifest.json`), manifestBytes);

// Earlier releases this policy goes on allowing (their signed manifests, by digest).
const allowed = [digest];
for (const folder of o.also) {
    for (const name of readdirSync(folder).filter((n) => n.endsWith(`.windows-x64.${o.env}.manifest.json`))) {
        const earlier = JSON.parse(readFileSync(path.join(folder, name)));
        const text = earlier.addon;
        if (!verify(null, Buffer.from(MANIFEST_PREFIX + text, 'utf8'), publicKey, Buffer.from(earlier.signature, 'base64'))) fail(`${name} is not signed with this key`);
        allowed.push(sha256(text));
    }
}
// Issued a minute back (a clock a little behind still takes it); it lasts `days` from then, so 90 is accepted (2026-12-04: it lasted
// 90 days and a minute, which the server refused).
const issued = now - 60000;
const policy = { schema: 1, purpose: 'n4n0-bridge-addon-policy', product: PRODUCT, environment: o.env, epoch, generation, issued: utc(issued),
    expires: utc(issued + days * DAY),recheckAfterSeconds: 60, offlineSeconds: 300, disabled: false, minimumVersions: {}, allowed: { 'windows-x64': [...new Set(allowed)] },
    revoked: [], release: { tag, packages: [digest] } };
writeFileSync(path.join(o.out, `${tag}.${o.env}.policy.json`), envelope('policy', POLICY_PREFIX, JSON.stringify(policy)));

console.log(JSON.stringify({ environment: o.env, keyId, publicKey: publicBase64, tag, version: o.version, sequence, epoch, generation, packageDigest: digest,
    expires: policy.expires, files: Object.fromEntries(files.map((f) => [f.name, f.sha256])) }, null, 1));
if (!existsSync(path.join(o.out, 'orbiters-bridge.exe'))) fail('the program was not placed');

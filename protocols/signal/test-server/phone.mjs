#!/usr/bin/env node
// Signal's own mock server (@signalapp/mock-server, which Signal Desktop's tests use), with people on it: Alice, whose
// phone links the app, and Bob and Carol, whom she knows. Nothing here reaches the real Signal.
//
//   node phone.mjs <directory>    writes server.json there for the adapter's test build, then ready.json with the
//                                 address that takes commands: POST {"do": ..., ...} answers {"ok"} or {"error"}
import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes, randomUUID } from 'node:crypto';
import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { readFileSync, writeFileSync } from 'node:fs';
import { basename, extname, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { gzipSync } from 'node:zlib';

const require = createRequire(import.meta.url);
const { Server, StorageState, Proto, ReceiptType } = require('@signalapp/mock-server');
const home = join(require.resolve('@signalapp/mock-server'), '../..');
const { Connection } = require(join(home, 'src/server/ws'));
const { parseAuthHeader, getDevicesKeysResult } = require(join(home, 'src/util.js'));
const { EMPTY_DATA_MESSAGE } = require(join(home, 'src/api/primary-device.js'));
const { encryptAttachment } = require(join(home, 'src/crypto.js'));
const { attachmentToPointer } = require(join(home, 'src/data/attachment.js'));
const { authenticatedGrpcRoute } = require(join(home, 'src/server/grpc/utils/route.js'));
const { fromServiceIdentifier } = require(join(home, 'src/server/grpc/utils/serviceId.js'));
const { WebSocketServer } = require('ws');
const { Aci } = require('@signalapp/libsignal-client');
const { BackupKey } = require('@signalapp/libsignal-client/dist/AccountKeys.js');
const { MessageBackupKey, Purpose, validate } = require('@signalapp/libsignal-client/dist/MessageBackup.js');
const [directory] = process.argv.slice(2);

const server = new Server({ cdn3Path: join(directory, 'cdn') });
await server.listen(0, '127.0.0.1');
speakAsPresage(server);

const people = {};
for (const name of ['Bob Tabby', 'Carol Manx']) {
  people[name.split(' ')[0].toLowerCase()] = await server.createPrimaryDevice({ profileName: name });
}
const { bob, carol } = people;
const alice = await server.createPrimaryDevice({ profileName: 'Alice Calico', contacts: [bob, carol] });
people.alice = alice;
let known = StorageState.getEmpty().updateAccount({
  profileKey: alice.profileKey.serialize(), givenName: 'Alice', familyName: 'Calico', readReceipts: true,
});
for (const friend of [bob, carol]) {
  const [givenName, familyName] = friend.profileName.split(' ');
  known = known.addContact(friend, { profileKey: friend.profileKey.serialize(), givenName, familyName, whitelisted: true });
}
await alice.setStorageState(known);

const got = Object.fromEntries(Object.keys(people).map((name) => [name, { messages: [], receipts: [], syncs: [] }]));
for (const [name, person] of Object.entries(people)) {
  collect(() => person.waitForMessage(), got[name].messages);
  collect(() => person.waitForReceipt(), got[name].receipts);
  collect(() => person.waitForSyncMessage(), got[name].syncs);
}
// Devices that show a code, the latest last.
const waiting = [];
collect(() => server.waitForProvision(), waiting);
const groups = {};
const said = new Map(); // What each wrote: `name text` to its timestamp.
const DAY = 24 * 60 * 60 * 1000;
const phone = { messages: longAgo(), key: null }; // What is on Alice's phone, and the key of the archive she promised.
let last = 0;

const commands = {
  // Alice's phone scans the code. It offers to send her chats only to an app that can take them, and she accepts or not.
  async scan({ url, history }) {
    const offers = new URL(url).searchParams.get('capabilities')?.split(',').includes('backup5');
    if (history && !offers) throw new Error('the code does not say that the app can take her chats');
    phone.key = history ? randomBytes(32) : null;
    alice.ephemeralBackupKey = phone.key ?? undefined;
    const pending = waiting.pop();
    if (!pending) throw new Error('no device waits to be linked');
    const before = (await others()).length;
    // The mock says that it is done only once the app has sent all its keys, which a phone wouldn't wait for.
    const linked = async () => { while ((await others()).length <= before) await sleep(50); };
    const linking = pending.complete({ provisionURL: url, primaryDevice: alice });
    await within(30, Promise.race([linking, linked()]), 'the device did not finish linking');
  },
  // Her phone sends the chats it promised, or a damaged archive, or says that it can't.
  async history({ how }) {
    if (!phone.key) throw new Error('alice did not choose to send her chats');
    const device = (await linked()).at(-1);
    if (how === 'refused') return server.provideTransferArchive(device, { error: 'CONTINUE_WITHOUT_UPLOAD' });
    const archive = await pack(frames(phone.messages), phone.key);
    if (how === 'damaged') archive[archive.length >> 1] ^= 1;
    const key = randomUUID();
    await server.storeAttachmentOnCdn(3, key, archive);
    await server.provideTransferArchive(device, { cdn: 3, key });
    return { messages: phone.messages.length, bytes: archive.length };
  },
  async devices() {
    return (await others()).length;
  },
  async group({ name }) {
    groups[name] = await alice.createGroup({ title: name, members: [alice, bob, carol] });
  },
  async say({ who, text, group }) {
    const timestamp = now();
    said.set(`${who} ${text}`, timestamp);
    const options = { timestamp, withProfileKey: true, sealed: true, group: group && find(groups, group) };
    phone.messages.push({ chat: group ?? who, who, text, at: timestamp });
    for (const device of await others()) await (await introduced(find(people, who), device)).sendText(device, text, options);
  },
  // They send the picture in this file, with the text or without.
  async picture({ who, file, text, group, width, height }) {
    const timestamp = now();
    if (text) said.set(`${who} ${text}`, timestamp);
    const contents = readFileSync(file);
    const uploaded = encryptAttachment(Buffer.concat([contents, Buffer.alloc(padded(contents.length) - contents.length)]));
    const cdnKey = randomUUID();
    await server.storeAttachmentOnCdn(3, cdnKey, uploaded.blob);
    const contentType = `image/${extname(file).slice(1).toLowerCase().replace('jpg', 'jpeg')}`;
    const attachments = [{
      ...attachmentToPointer(cdnKey, { ...uploaded, size: contents.length }),
      contentType, cdnNumber: 3, fileName: basename(file), width: width ?? null, height: height ?? null,
    }];
    const person = find(people, who);
    phone.messages.push({ chat: group ?? who, who, text, at: timestamp, file: { ...attachments[0], hash: sha256(contents) } });
    const options = { timestamp, sealed: true, group: group && find(groups, group) };
    const content = { content: { dataMessage: {
      ...EMPTY_DATA_MESSAGE, body: text || null, attachments, timestamp: BigInt(timestamp),
      groupV2: options.group?.toContext() ?? null, profileKey: person.profileKey.serialize(),
    } }, pniSignatureMessage: null, senderKeyDistributionMessage: null };
    for (const device of await others()) await (await introduced(person, device)).sendRaw(device, content, options);
  },
  // The SHA-256 of each picture they got from Alice with this text, or without any, or the files in base64.
  async pictured({ who, text, files }) {
    return got[who].messages
      .filter((m) => from(m, alice) && m.body === (text ?? ''))
      .flatMap((m) => m.dataMessage.attachments)
      .filter((a) => a.contentType?.startsWith('image/'))
      .map((a) => (files ? download(a).toString('base64') : sha256(download(a)).toString('hex')));
  },
  // Alice writes on her phone, which tells her other devices.
  async phone({ to, text }) {
    const timestamp = now();
    const options = { timestamp, destinationServiceId: find(people, to).device.aci };
    phone.messages.push({ chat: to, who: 'alice', text, at: timestamp });
    for (const device of await others()) {
      await server.send(device, await (await introduced(alice, device)).encryptSyncSent(device, text, options));
    }
  },
  async heard({ who, text }) {
    return got[who].messages.filter((m) => from(m, alice) && m.body === text).length;
  },
  // They got, or read, this message of Alice's.
  async receipt({ who, text, type }) {
    const message = got[who].messages.find((m) => from(m, alice) && m.body === text);
    if (!message) throw new Error(`${who} has no message ${JSON.stringify(text)}`);
    const options = { timestamp: now(), type: ReceiptType[type], messageTimestamps: [Number(message.dataMessage.timestamp)] };
    for (const device of await linked()) await (await introduced(find(people, who), device)).sendReceipt(device, options);
  },
  // Whether they were told that Alice has read this message of theirs.
  async told({ who, text }) {
    const timestamp = said.get(`${who} ${text}`);
    if (!timestamp) throw new Error(`${who} never wrote ${JSON.stringify(text)}`);
    return got[who].receipts.some(({ receiptMessage: r }) =>
      r.type === Proto.ReceiptMessage.Type.READ && r.timestamp.some((t) => Number(t) === timestamp));
  },
};

const control = createServer(async (request, response) => {
  let answer;
  try {
    const { do: command, ...options } = JSON.parse(await body(request));
    answer = { ok: (await find(commands, command)(options)) ?? null };
  } catch (error) {
    answer = { error: error.message };
  }
  response.end(JSON.stringify(answer));
});
await new Promise((done) => control.listen(0, '127.0.0.1', done));

const certificate = (name) => readFileSync(join(home, 'certs', name), 'utf8');
writeFileSync(join(directory, 'server.json'), JSON.stringify({
  url: `https://localhost:${server.https.address().port}`,
  ca: certificate('ca-cert.pem'),
  trust_root: JSON.parse(certificate('trust-root.json')).publicKey,
  zk_params: JSON.parse(certificate('zk-params.json')).publicParams,
}));
writeFileSync(join(directory, 'ready.json'), JSON.stringify({ control: `http://127.0.0.1:${control.address().port}` }));
console.log('ready');

function find(things, name) {
  if (!Object.hasOwn(things, name)) throw new Error(`no ${name} among ${Object.keys(things).join(', ')}`);
  return things[name];
}

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest();
}

// As Signal's apps do, so that a file's length tells less.
function padded(length) {
  return Math.max(541, Math.floor(1.05 ** Math.ceil(Math.log(length) / Math.log(1.05))));
}

// What their app would show: refuses a file that isn't the one the message describes.
function download({ attachmentIdentifier, key, digest, size }) {
  const file = readFileSync(join(directory, 'cdn/attachments', attachmentIdentifier.cdnKey));
  const [iv, encrypted, mac] = [file.subarray(0, 16), file.subarray(16, -32), file.subarray(-32)];
  const wanted = createHmac('sha256', key.subarray(32)).update(iv).update(encrypted).digest();
  if (!wanted.equals(mac) || !sha256(file).equals(Buffer.from(digest))) throw new Error('the picture is damaged');
  const decipher = createDecipheriv('aes-256-cbc', key.subarray(0, 32), iv);
  return Buffer.concat([decipher.update(encrypted), decipher.final()]).subarray(0, size);
}

// What Alice's phone has from before the run. What disappears has a timer, and some time `left` when she sends it.
function longAgo() {
  const ago = (days, chat, who, text, more) => {
    const at = Date.now() - days * DAY;
    if (who !== 'alice') said.set(`${who} ${text}`, at);
    return { chat, who, text, at, ...more };
  };
  const fox = ago(800, 'bob', 'bob', 'Did you see the fox in the garden?');
  return [
    ...Array.from({ length: 1200 }, (_, i) => ago(2100 - i, 'bob', i % 2 ? 'bob' : 'alice', `Walk ${i + 1}`)),
    fox,
    ago(799, 'bob', 'alice', 'Yes, with three cubs', { quote: fox, reaction: { who: 'bob', emoji: '❤️' } }),
    ago(30, 'bob', 'bob', 'Dinner at eight', { before: 'Dinner at seven' }),
    ago(20, 'bob', 'bob', 'The gate code is 4711', { timer: DAY, left: 45_000 }),
    ago(10, 'bob', 'bob', 'Only for your eyes', { once: true }),
    ago(1, 'bob', 'alice', 'Gone in four weeks', { timer: 28 * DAY, left: 27 * DAY }),
    ...Array.from({ length: 40 }, (_, i) => ago(3 - i / 100, 'carol', 'carol', `Seedling ${i + 1}`, { timer: 28 * DAY, unread: true })),
    ago(2, 'carol', 'carol', 'Are you coming on Saturday?', { timer: 28 * DAY, unread: true }),
    ago(1000, 'Old flatmates', 'bob', 'Who has the spare key?'),
  ];
}

// Her chats as the frames of Signal's backup.proto, with the numbers of its fields.
function frames(messages) {
  const names = ['alice', 'bob', 'carol', 'Old flatmates', ...Object.keys(groups)];
  const number = (name) => names.indexOf(name) + 1;
  const member = (person) => [7, proto([1, person.device.aciRawUuid], [2, 1])];
  const group = (key, title, members) => proto([1, key], [2, true], [5, proto([2, proto([1, title])], [6, 1], ...members.map(member))]);
  const recipient = (name) => {
    if (name === 'alice') return [5, proto()];
    if (name === 'Old flatmates') return [3, group(randomBytes(32), name, [bob])];
    if (groups[name]) return [3, group(groups[name].secretParams.getMasterKey().serialize(), name, [alice, bob, carol])];
    const { device, profileKey, profileName } = people[name];
    const [givenName, familyName] = profileName.split(' ');
    return [2, proto([1, device.aciRawUuid], [7, proto()], [9, profileKey.serialize()], [10, true], [11, givenName], [12, familyName])];
  };
  const text = (body) => proto([1, body]);
  const pointer = (f) => proto([4, f.contentType], [7, f.fileName], [8, f.width ?? undefined], [9, f.height ?? undefined], [13,
    proto([1, f.key], [10, f.hash], [3, f.size], [4, f.attachmentIdentifier.cdnKey], [5, 3], [6, Date.now()])]);
  const item = (m) => {
    if (m.once) return [18, proto([1, proto([1, proto([4, 'image/jpeg'], [13, proto()])])])];
    return [11, proto(
      [1, m.quote && proto([1, m.quote.at], [2, number(m.quote.who)], [3, text(m.quote.text)], [5, 1])],
      [2, m.text ? text(m.text) : undefined],
      [3, m.file && proto([1, pointer(m.file)], [3, true])],
      [6, m.reaction && proto([1, m.reaction.emoji], [2, number(m.reaction.who)], [3, m.at + 1], [4, 1])],
    )];
  };
  const others = (chat) => (['bob', 'carol'].includes(chat) ? [chat] : ['bob', 'carol']);
  const message = (m) => proto(
    [1, number(m.chat)], [2, number(m.who)], [3, m.at], [4, m.left && Date.now() - m.timer + m.left], [5, m.timer],
    [6, m.before && message({ ...m, text: m.before, at: m.at - 1000, before: undefined })],
    m.who === 'alice'
      ? [9, proto(...others(m.chat).map((to) => [1, proto([1, number(to)], [2, m.at], [5, proto([1, true])])]))]
      : [8, proto([1, m.at + 1], [3, !m.unread], [4, true])],
    item(m),
  );
  const timers = { carol: 28 * DAY };
  const settings = proto([1, true], [17, 2], [18, proto([3, proto()])], [23, 1], [28, 1], [29, 1]);
  return [
    proto([1, 1], [2, Date.now()], [3, alice.mediaRootBackupKey], [4, 'phone.mjs'], [5, 'phone.mjs']),
    proto([1, proto([1, alice.profileKey.serialize()], [4, 'Alice'], [5, 'Calico'], [9, settings])]),
    ...names.map((name) => proto([2, proto([1, number(name)], recipient(name))])),
    ...names.map((name) => proto([3, proto([1, number(name)], [2, number(name)], [5, timers[name]], [10, 1])])),
    ...messages.map((m) => proto([4, message(m)])),
  ];
}

// A protobuf message of fields by number: whole numbers, or bytes, text and messages. Without those that are undefined.
function proto(...fields) {
  return Buffer.concat(fields.filter(([, value]) => value !== undefined).flatMap(([field, value]) => {
    if (['number', 'boolean'].includes(typeof value)) return [varint(field * 8), varint(Number(value))];
    const bytes = Buffer.from(value);
    return [varint(field * 8 + 2), varint(bytes.length), bytes];
  }));
}

function varint(value) {
  const bytes = [];
  for (; value > 127; value = Math.floor(value / 128)) bytes.push((value % 128) + 128);
  return Buffer.from([...bytes, value]);
}

// As Signal's phones make it, which Signal's own library has to confirm.
async function pack(frames, key) {
  const backupKey = new BackupKey(key);
  const backupId = backupKey.deriveBackupId(Aci.parseFromServiceIdString(alice.device.aci));
  const keys = new MessageBackupKey({ backupKey, backupId });
  const zipped = gzipSync(Buffer.concat(frames.flatMap((frame) => [varint(frame.length), frame])));
  const iv = randomBytes(16);
  const cipher = createCipheriv('aes-256-cbc', keys.aesKey, iv);
  const encrypted = [iv, cipher.update(zipped), cipher.update(Buffer.alloc(padded(zipped.length) - zipped.length)), cipher.final()];
  const archive = Buffer.concat(encrypted);
  const file = Buffer.concat([archive, createHmac('sha256', keys.hmacKey).update(archive).digest()]);
  const reader = () => {
    let at = 0;
    return { read: async (n) => file.subarray(at, (at += n)), skip: async (n) => { at += n; }, close: async () => {} };
  };
  const { ok, errorMessage, unknownFieldMessages } =
    await validate(keys, Purpose.DeviceTransfer, reader, BigInt(file.length));
  if (!ok || unknownFieldMessages.length) throw new Error(`no valid archive: ${errorMessage ?? unknownFieldMessages}`);
  return file;
}

// Alice's devices besides her phone.
async function others() {
  return (await server.getAllDevicesByServiceId(alice.device.aci)).filter((device) => device !== alice.device);
}

async function linked() {
  const devices = await others();
  if (!devices.length) throw new Error('no device is linked');
  return devices;
}

// The mock's people don't fetch the keys to write to a device by themselves.
const met = new Set();
async function introduced(person, device) {
  const pair = `${person.device.aci} ${device.debugId}`;
  if (!met.has(pair)) {
    met.add(pair);
    await person.addSingleUseKey(device, await device.popSingleUseKey());
  }
  return person;
}

function from({ source }, person) {
  return source.aci === person.device.aci;
}

// Signal names messages by sender and time, so no two may have the same.
function now() {
  last = Math.max(Date.now(), last + 1);
  return last;
}

// The mock gives up waiting after a while, as a test would.
async function collect(next, into) {
  for (;;) {
    try {
      into.push(await next());
    } catch (error) {
      if (!/timeout$/.test(error.message)) throw error;
    }
  }
}

async function within(seconds, promise, otherwise) {
  let timer;
  const late = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(otherwise)), seconds * 1000); });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

async function body(request) {
  const parts = [];
  for await (const part of request) parts.push(part);
  return Buffer.concat(parts);
}

// The mock serves only what Signal Desktop uses. The real servers also take the older ways, which presage goes: websockets
// and the chat server's calls over HTTP/1, storage on a host of its own, and groups without endorsements.
function speakAsPresage(server) {
  const { https } = server;
  const sockets = new WebSocketServer({ noServer: true });
  https.on('upgrade', (request, socket, head) => {
    sockets.handleUpgrade(request, socket, head, (ws) => {
      const connection = new Connection(request, ws, server);
      const { router } = connection;
      const run = router.run.bind(router);
      router.run = (asked) => answer(run, asked.path === '/v1/accounts/attributes' ? withRecovery(asked) : asked);
      connection.start(ws).catch(() => ws.close());
    });
  });

  // Signal Desktop fetches keys without saying who asks, so the mock has only that call.
  const getPreKeys = authenticatedGrpcRoute(server, 'org.signal.chat.keys.Keys/GetPreKeys', async ({ targetIdentifier, deviceId }) => {
    const id = fromServiceIdentifier(targetIdentifier);
    const devices = (await server.getAllDevicesByServiceId(id)).filter((d) => deviceId == null || d.deviceId === deviceId);
    if (!devices.length || server.isUnregistered(id)) return { response: { targetNotFound: {} } };
    const keys = await getDevicesKeysResult(devices[0].getServiceIdKind(id), devices);
    const bytes = (key) => key && Object.fromEntries(
      Object.entries(key).map(([name, value]) => [name, name === 'keyId' ? value : Buffer.from(value, 'base64')]));
    const bundles = keys.devices.map((d) => [d.deviceId, {
      ecSignedPreKey: bytes(d.signedPreKey), ecOneTimePreKey: bytes(d.preKey) ?? null, kemOneTimePreKey: bytes(d.pqPreKey),
      registrationId: d.registrationId,
    }]);
    return { response: { preKeys: {
      identityKey: Buffer.from(keys.identityKey, 'base64'), devicePreKeys: new Map(bundles),
      unrestrictedUnidentifiedAccess: false, unidentifiedAccessKeyFingerprint: null,
    } } };
  });

  const [mock] = https.listeners('request');
  https.removeListener('request', mock);
  https.on('request', async (request, response) => {
    const { pathname, search } = new URL(request.url, 'https://localhost');
    if (pathname === '/org.signal.chat.keys.Keys/GetPreKeys') return getPreKeys(request, response, '');
    // Signal's CDN has what is uploaded at the same path as the rest.
    if (pathname.startsWith('/attachments/') && !(await server.fetchAttachment(pathname.split('/')[2]))) {
      request.url = `/cdn3${pathname}`;
    }
    // presage begins an upload and then sends the file, which the mock looks for without the directory in its name.
    if (['HEAD', 'PATCH'].includes(request.method)) request.url = pathname.replace('/cdn3/attachments/', '/cdn3/attachments%2F');
    if (request.httpVersionMajor === 2 || pathname.startsWith('/attachments/') || pathname.startsWith('/cdn3/')) {
      return mock(request, response);
    }
    if (/^\/v1\/groups\/?$/.test(pathname) && request.method === 'GET') {
      const end = response.end.bind(response);
      response.end = (answer) => {
        if (response.statusCode !== 200) return end(answer);
        const group = Proto.Group.encode(Proto.GroupResponse.decode(answer).group);
        response.setHeader('Content-Length', group.length);
        return end(group);
      };
      request.url = '/storageService/v2/groups';
      return mock(request, response);
    }
    if (/^\/v2\/groups/.test(pathname) || /^\/v1\/storage\/(manifest|read|$)/.test(pathname)) {
      request.url = `/storageService${pathname.replace(/^\/v2\/groups\/$/, '/v2/groups')}${search}`;
      return mock(request, response);
    }
    const { status, headers, body: answer } = await chat(request, pathname + search).catch((error) => {
      console.error(request.method, pathname, error);
      return { status: 500, headers: [], body: Buffer.alloc(0) };
    });
    if (status >= 400) console.error(request.method, pathname, status, answer.toString());
    for (const header of headers) response.setHeader(...header.split(/:(.*)/s, 2));
    response.writeHead(status).end(answer);
  });

  // The mock insists on a recovery password, which the real server doesn't.
  function withRecovery(asked) {
    return { ...asked, body: Buffer.from(JSON.stringify({ recoveryPassword: '', ...JSON.parse(Buffer.from(asked.body)) })) };
  }

  // The mock has these calls in its websocket only. This connection isn't the device's, so nothing is delivered to it.
  async function chat(request, path) {
    const connection = new Connection(request, { on() {}, once() {}, close() {} }, server);
    const linking = path === '/v1/devices/link';
    const { username, password } = parseAuthHeader(request.headers.authorization);
    // presage names the account by its number here, which the mock wants by its id. The real server reads the password only.
    if (linking && username === alice.device.number) {
      request.headers.authorization = `Basic ${Buffer.from(`${alice.device.aci}:${password}`).toString('base64')}`;
    }
    if (password && !linking) {
      connection.device = await server.auth(username, password);
      if (!connection.device) return { status: 401, headers: [], body: Buffer.alloc(0) };
      connection.router.setIsAuthenticated(true);
    }
    const headers = Object.entries(request.headers)
      .filter(([name]) => linking || name !== 'authorization')
      .map(([name, value]) => `${name}:${value}`);
    const run = connection.router.run.bind(connection.router);
    return answer(run, { verb: request.method, path, headers, body: await body(request), id: 0n });
  }

  // The mock waits for the phone's archive for as long as it takes, and the real server only as long as it is asked to.
  async function answer(run, asked) {
    const { pathname, searchParams } = new URL(asked.path, 'https://localhost');
    const answered = run(asked);
    if (pathname !== '/v1/devices/transfer_archive') return answered;
    const late = sleep(Number(searchParams.get('timeout')) * 1000, { id: asked.id, status: 204, message: null, headers: [], body: Buffer.alloc(0) });
    return Promise.race([answered, late]);
  }
}

// Local signing exercise. Private keys exist only in this process.
import { generateKeyPairSync, sign, createHash } from "node:crypto"
import { readFileSync, mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { unzipSync } from "fflate"
import { parseManifest } from "./tools/manifest"

import { pluginLimits } from "./create"

const limits = pluginLimits()
function authority() {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519")
  const { x } = publicKey.export({ format: "jwk" })
  return {
    public: Buffer.from(x!, "base64url").toString("hex"),
    sign(domain: string, data: Uint8Array) {
      return sign(null, Buffer.concat([Buffer.from(domain + "\0"), data]), privateKey).toString("hex")
    },
  }
}

function signedIndex(root: ReturnType<typeof authority>, data: unknown) {
  const payload = JSON.stringify(data)
  return JSON.stringify({ payload, signature: root.sign("yezi-index-v1", Buffer.from(payload)) })
}

type Release = ReturnType<typeof release> & { key: string, signature: string }
type Role = "publisher" | "official" | "rejection"
function release(zip: Uint8Array, sequence: number, role: Role) {
  if (zip.length > limits.zip_bytes) throw Error("Package too large")
  const files = unzipSync(zip, { filter: f => f.name === "plugin.json" && f.originalSize <= limits.manifest_bytes })
  if (!files["plugin.json"]) throw Error("Missing plugin.json")
  const raw = new TextDecoder("utf-8", { fatal: true }).decode(files["plugin.json"])
  const manifest: ReturnType<typeof parseManifest> = role === "rejection" ? JSON.parse(raw) : parseManifest(raw)
  const { id, version, api } = manifest
  const { publisher, purpose, purpose_en } = JSON.parse(raw)
  if (!publisher || !purpose) throw Error("A reviewed publisher and purpose are required")
  const requires = api !== 1 ? manifest.requires! : [
    ...manifest.permissions.content!.map(k => "content." + k),
    "result.markdown", "result.text",
    ...(manifest.settings.some(s => s.kind === "dynamic") ? ["settings.dynamic"] : []),
    ...(manifest.permissions.network.length ? ["network.https"] : []),
  ]
  const digest = createHash("sha256").update(zip).digest()
  const sha256 = digest.toString("hex")
  return {
    published: sequence, listed: true, reviewed: true, app: ">=0.4.2, <1.0.0",
    target: "windows-x86_64", mode: "shared-bun", notes: "Local review " + version,
    record: {
      publisher: String(publisher), official: role === "official", id, version, api, requires,
      manifest, bytes: zip.length, sha256, path: sha256 + ".zip", history: [],
      icon: "package", summary: String(purpose), summary_en: purpose_en as string | undefined,
    },
  }
}

export function testMarket(source: string, now = Math.floor(Date.now() / 1000)) {
  const url = new URL(source)
  if (url.protocol !== "http:" || url.hostname !== "127.0.0.1" || !url.port ||
    source !== url.origin + "/index.json") throw Error("An isolated loopback URL is required")
  const root = authority()
  const official = authority()
  const authors = new Map<string, ReturnType<typeof authority>>()
  const files = new Map<string, Uint8Array>()
  const index = {
    format: 1, source, sequence: 1, issued: now, expires: now + 3600,
    publishers: [] as { publisher: string, keys: { public: string, since: number }[], ids: string[] }[],
    packages: [] as Release[],
    revocations: [] as Record<string, string>[],
  }
  function publish(zip: Uint8Array, role: Role) {
    const record = release(zip, index.sequence, role)
    const { publisher, id, path } = record.record
    let author = authors.get(publisher)
    if (author && (author === official) !== record.record.official) throw Error("Cannot change a publisher's signing role")
    if (!author) {
      author = record.record.official ? official : authority()
      authors.set(publisher, author)
      index.publishers.push({ publisher, keys: [{ public: author.public, since: index.sequence }], ids: [] })
    }
    const owner = index.publishers.find(p => p.publisher === publisher)!
    if (!owner.ids.includes(id)) owner.ids.push(id)
    const signature = author.sign("yezi-package-v1", Buffer.from(record.record.sha256, "hex"))
    const item = { ...record, key: author.public, signature }
    index.packages.push(item)
    files.set(path, zip)
    return item
  }
  return {
    index, files, root: root.public, official: official.public,
    signed: () => signedIndex(root, index),
    add: (zip: Uint8Array, options?: { official: true }) => publish(zip, options?.official ? "official" : "publisher"),
    addRejectionFixture: (zip: Uint8Array) => publish(zip, "rejection"),
  }
}

if (import.meta.main) {
  const [directory, port, ...files] = process.argv.slice(2)
  if (!files.length) throw Error("test-market.ts <new directory> <loopback port> <reviewed ZIP>...")
  const market = testMarket("http://127.0.0.1:" + port + "/index.json")
  for (const file of files) market.add(readFileSync(file))
  mkdirSync(directory)
  for (const [path, data] of market.files) writeFileSync(join(directory, path), data, { flag: "wx" })
  writeFileSync(join(directory, "index.json"), market.signed(), { flag: "wx" })
  console.log(JSON.stringify({ source: market.index.source, root: market.root, official: market.official }))
}

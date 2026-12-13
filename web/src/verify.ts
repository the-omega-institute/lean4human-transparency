export type Checkpoint = { size: number, root: string }
export type Inclusion = { kind: 'inclusion', index: number, entry: string, path: string[], checkpoint: Checkpoint }
export type Consistency = { kind: 'consistency', previous: Checkpoint, path: string[], checkpoint: Checkpoint }
export type Proof = Inclusion | Consistency
export type Snapshot = {
  checkpoint: Checkpoint
  entries: { index: number, entry: string }[]
  nextStart: number | null
}
export type Step = { left: boolean, sibling: string, hash: string }

const empty = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855'
const encoder = new TextEncoder()
const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v)
const integer = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0
const hash = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v)
// TextEncoder would silently substitute U+FFFD for isolated UTF-16 surrogates.
const utf8 = (v: unknown): v is string => typeof v === 'string' && !/[\ud800-\udfff]/u.test(v)

export function validCheckpoint(value: unknown): value is Checkpoint {
  return record(value) && integer(value.size) && hash(value.root) && (value.size > 0 || value.root === empty)
}

function same(a: Checkpoint, b: Checkpoint): boolean {
  return a.size === b.size && a.root === b.root
}

async function digest(tag: number, bytes: Uint8Array): Promise<string> {
  const message = new Uint8Array(1 + bytes.length)
  message[0] = tag
  message.set(bytes, 1)
  const result = await crypto.subtle.digest('SHA-256', message)
  return Array.from(new Uint8Array(result), byte => byte.toString(16).padStart(2, '0')).join('')
}

export function leaf(entry: string): Promise<string> {
  return digest(0, encoder.encode(entry))
}

function branch(left: string, right: string): Promise<string> {
  const joined = left + right
  const bytes = new Uint8Array(64)
  for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(joined.slice(2 * i, 2 * i + 2), 16)
  return digest(1, bytes)
}

// RFC 9162 sections 2.1.3 and 2.1.4. Never use bitwise operations on 53-bit indices.
export async function verify(proof: unknown, pinned: unknown): Promise<Step[] | null> {
  if (!record(proof) || !validCheckpoint(pinned) || !validCheckpoint(proof.checkpoint)) return null
  const { checkpoint, path } = proof
  if (!Array.isArray(path) || path.length > 54 || !path.every(hash)) return null
  let index: number, current: string, prefix: string | undefined
  let last = checkpoint.size - 1, start = 0
  if (proof.kind === 'inclusion') {
    if (!same(checkpoint, pinned) || !integer(proof.index) || proof.index > last || !utf8(proof.entry)) return null
    index = proof.index
    current = await leaf(proof.entry)
  } else if (proof.kind === 'consistency') {
    if (!validCheckpoint(proof.previous) || !same(proof.previous, pinned) || pinned.size > checkpoint.size) return null
    if (pinned.size === 0 || pinned.size === checkpoint.size) {
      return path.length === 0 && (pinned.size === 0 || same(pinned, checkpoint)) ? [] : null
    }
    index = pinned.size - 1
    while (index % 2 === 1) {
      index = Math.floor(index / 2)
      last = Math.floor(last / 2)
    }
    if (index === 0) current = pinned.root
    else {
      if (!path.length) return null
      current = path[start++]!
    }
    prefix = current
  } else return null

  const steps: Step[] = []
  for (const sibling of path.slice(start)) {
    if (last === 0) return null
    const left = index % 2 === 1 || index === last
    if (left) {
      current = await branch(sibling, current)
      if (prefix !== undefined) prefix = await branch(sibling, prefix)
      while (index > 0 && index % 2 === 0) {
        index /= 2
        last = Math.floor(last / 2)
      }
    } else current = await branch(current, sibling)
    steps.push({ left, sibling, hash: current })
    index = Math.floor(index / 2)
    last = Math.floor(last / 2)
  }
  return last === 0 && current === checkpoint.root && (prefix === undefined || prefix === pinned.root) ? steps : null
}

// Retain only completed subtrees corresponding to the set bits in the entry count.
export async function verifySnapshot(input: unknown, pinned: unknown): Promise<boolean> {
  const pages = Array.isArray(input) ? input : [input]
  if (!pages.length || !validCheckpoint(pinned)) return false
  const peaks: string[] = []
  let count = 0
  for (const [i, page] of pages.entries()) {
    if (!record(page) || !validCheckpoint(page.checkpoint) || !same(page.checkpoint, pinned)) return false
    if (!Array.isArray(page.entries) || (!page.entries.length && (pinned.size !== 0 || pages.length !== 1))) return false
    for (const row of page.entries) {
      if (!record(row) || row.index !== count || count >= pinned.size || !utf8(row.entry)) return false
      let current = await leaf(row.entry)
      for (let n = count; n % 2 === 1; n = Math.floor(n / 2)) current = await branch(peaks.pop()!, current)
      peaks.push(current)
      count++
    }
    if (page.nextStart !== (i + 1 < pages.length ? count : null)) return false
  }
  let root = peaks.pop() ?? empty
  while (peaks.length) root = await branch(peaks.pop()!, root)
  return count === pinned.size && root === pinned.root
}

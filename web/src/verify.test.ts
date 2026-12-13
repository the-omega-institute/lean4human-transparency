import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import test from 'node:test'
import { leaf, validCheckpoint, verify, verifySnapshot, type Snapshot } from './verify.ts'

const hashLeaf = (raw: string) => createHash('sha256').update('\x00' + raw).digest('hex')
const branch = (a: string, b: string) => createHash('sha256').update('\x01').update(a + b, 'hex').digest('hex')
const empty = { size: 0, root: createHash('sha256').digest('hex') }
const entry = '{"data":"甲🚀"}'
const [a, b, c, d] = [hashLeaf(entry), hashLeaf('2'), hashLeaf('3'), hashLeaf('4')] as const
const ab = branch(a, b)
const three = { size: 3, root: branch(ab, c) }
const four = { size: 4, root: branch(ab, branch(c, d)) }

test('includes exact UTF-8 bytes and returns steps only for a verified path', async () => {
  const proof = { kind: 'inclusion', index: 0, entry, path: [b, c], checkpoint: three }
  assert.equal(await leaf(entry), a)
  assert.deepEqual(await verify(proof, three), [
    { left: false, sibling: b, hash: ab }, { left: false, sibling: c, hash: three.root }
  ])
  assert.deepEqual(await verify({ ...proof, entry: '3', index: 2, path: [ab] }, three),
    [{ left: true, sibling: ab, hash: three.root }])
  for (const change of [{ entry: entry + ' ' }, { path: [c, b] }, { path: [b, c, d] },
    { path: ['not hex', c] }, { path: [b] }, { index: 1 }, { index: 0.5 }, { index: 3 },
    { index: -1 }, { kind: 'unknown' }, { checkpoint: four }]) {
    assert.equal(await verify({ ...proof, ...change }, three), null)
  }
  assert.equal(await verify(proof, { ...three, root: a }), null)
  const one = { size: 1, root: hashLeaf('\ufffd') }
  const single = { ...proof, entry: '\ufffd', checkpoint: one, path: [] }
  assert.deepEqual(await verify(single, one), [])
  assert.equal(await verify({ ...single, entry: '\ud800' }, one), null)
})

test('folds an unbalanced seven-leaf path against the independent RFC 9162 vector', async () => {
  // transparency-dev/merkle v0.0.2 testonly/constants.go, also tested by the Rust verifier.
  const checkpoint = { size: 7, root: 'ddb89be403809e325750d3d263cd78929c2942b7942a34b77e122c9594a74c8c' }
  const firstFour = 'd37ee418976dd95753c1c73862b9398fa2a2cf9b4ff0fdfe8b30cd95209614b7'
  const path = [hashLeaf('@ABC'), hashLeaf('PQRSTUVW'), firstFour]
  const steps = await verify({ kind: 'inclusion', checkpoint, index: 4, entry: '01', path }, checkpoint)
  assert.deepEqual(steps?.map(step => step.left), [false, false, true])
  assert.equal(steps?.at(-1)?.hash, checkpoint.root)
})

test('rebuilds both roots of a consistency proof and checks the saved prefix', async () => {
  const extension = { kind: 'consistency', previous: three, checkpoint: four, path: [c, d, ab] }
  assert.deepEqual(await verify(extension, three), [
    { left: false, sibling: d, hash: branch(c, d) }, { left: true, sibling: ab, hash: four.root }
  ])
  const two = { size: 2, root: ab }
  assert.ok(await verify({ ...extension, previous: two, path: [branch(c, d)] }, two))
  const forged = { size: 3, root: branch(ab, d) }
  assert.equal(await verify(extension, forged), null)
  assert.equal(await verify({ ...extension, previous: forged }, forged), null)
  assert.equal(await verify({ ...extension, checkpoint: { ...four, root: a } }, three), null)
  assert.equal(await verify({ ...extension, path: [c, d] }, three), null)
  assert.equal(await verify({ ...extension, path: [] }, three), null)
})

test('handles empty, equal and invalid checkpoints', async () => {
  const extension = { kind: 'consistency', previous: empty, checkpoint: three, path: [] }
  assert.deepEqual(await verify(extension, empty), [])
  assert.deepEqual(await verify({ ...extension, previous: three }, three), [])
  assert.equal(await verify({ ...extension, previous: four }, four), null)
  assert.equal(await verify({ ...extension, path: [a] }, empty), null)
  const other = { ...three, root: a }
  assert.equal(await verify({ ...extension, previous: other }, other), null)
  assert.equal(validCheckpoint(empty), true)
  for (const value of [undefined, null, [], { ...empty, root: a }, { ...three, root: a.toUpperCase() },
    { ...three, size: -1 }, { ...three, size: '3' }, { ...three, size: 2 ** 53 }, { ...three, root: a + '\n' }]) {
    assert.equal(validCheckpoint(value), false)
    assert.equal(await verify(extension, value), null)
    assert.equal(await verify(value, empty), null)
  }
})

test('replays all pages at one fixed size and rejects gaps, truncation and replacement', async () => {
  const entries = [entry, '2', '3'].map((entry, index) => ({ entry, index }))
  const page: Snapshot = { checkpoint: three, entries, nextStart: null }
  const first = { ...page, entries: entries.slice(0, 2), nextStart: 2 }
  const last = { ...page, entries: entries.slice(2) }
  const zero = { checkpoint: empty, entries: [], nextStart: null }
  assert.ok(await verifySnapshot(zero, empty))
  assert.equal(await verifySnapshot([zero, zero], empty), false)
  assert.ok(await verifySnapshot(page, three))
  assert.ok(await verifySnapshot([first, last], three))
  for (const pages of [null, [], [first], [last, first], [page, page], [first, { ...last, checkpoint: four }],
    [{ ...first, nextStart: 1 }, last], [first, { ...last, nextStart: 3 }],
    [first, { ...last, entries: [{ index: 2, entry: '3 ' }] }],
    [{ ...page, entries: entries.slice(0, 2) }], [{ ...page, entries: [{ index: 1, entry }] }]]) {
    assert.equal(await verifySnapshot(pages, three), false)
  }
  assert.equal(await verifySnapshot(page, four), false)
})

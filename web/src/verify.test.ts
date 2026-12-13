import assert from 'node:assert/strict'
import test from 'node:test'
import { createHash, generateKeyPairSync, sign } from 'node:crypto'
import { check, type Proof } from './verify.ts'

const pair = generateKeyPairSync('ed25519')
const key = pair.publicKey.export({type:'spki',format:'der'}).toString('base64')
const entry = '{"data":"甲"}'
const leaf = (raw: string) => createHash('sha256').update('\x00' + raw).digest('hex')
const branch = (left:string, right:string) => createHash('sha256').update('\x01').update(left+right,'hex').digest('hex')
const a = leaf(entry), b = leaf('2'), c = leaf('3'), d = leaf('4')
const ab = branch(a,b), abc = branch(ab,c), abcd = branch(ab,branch(c,d))
function seal(size:number, root:string) {
  const data = Buffer.from('transparency/v1\n'+size+'\n'+root+'\n')
  return {size,root,signature:sign(null,data,pair.privateKey).toString('base64')}
}
const proof: Proof = {kind:'inclusion', index:0, entry, path:[b,c], checkpoint:seal(3,abc)}

test('checks the original UTF-8 bytes, sibling order, signature and key', async () => {
  const result = await check(proof,key)
  assert.equal(result.valid,true)
  assert.deepEqual(result.steps.map(s => s.hash), [a,ab,abc])
  for (const change of [{entry:entry+' '},{path:[c,b]},{path:[b,c,c]},{path:['zz',c]},
    {index:3},{index:1},{index:0.5},{checkpoint:{...proof.checkpoint,signature:''}}]) {
    assert.equal((await check({...proof,...change},key)).valid,false)
  }
  assert.equal((await check(proof,key.slice(1))).valid,false)
  assert.equal((await check({...proof,entry:'3',index:2,path:[ab]},key)).valid,true)
})

test('reconstructs two signed roots, checks saved checkpoint and rejects divergent histories', async () => {
  const previous = seal(3,abc)
  const extension:Proof = {kind:'consistency',previous,checkpoint:seal(4,abcd),path:[c,d,ab]}
  assert.equal((await check(extension,key,previous)).valid,true)
  assert.equal((await check(extension,key,seal(3,branch(ab,d)))).valid,false)
  assert.equal((await check({...extension,previous:seal(3,branch(ab,d))},key)).valid,false)
  assert.equal((await check({...extension,path:[c,d]},key)).valid,false)
  assert.equal((await check({...extension,previous:seal(2,ab),path:[branch(c,d)]},key)).valid,true)
})

test('checks empty and equal-size boundaries and rejects malformed input', async () => {
  const empty = seal(0,createHash('sha256').digest('hex'))
  const extension:Proof = {kind:'consistency',previous:empty,checkpoint:seal(1,a),path:[]}
  assert.equal((await check(extension,key)).valid,true)
  assert.equal((await check({...extension,previous:seal(1,a)},key)).valid,true)
  assert.equal((await check({...extension,previous:seal(1,b)},key)).valid,false)
  assert.equal((await check({...extension,path:[b]},key)).valid,false)
  assert.equal((await check({kind:'unknown'},key)).valid,false)
  assert.equal((await check(null,key)).valid,false)
})

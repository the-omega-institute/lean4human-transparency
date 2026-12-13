import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {Ledger} from './ledger.ts'
import {read, webFile} from './server.ts'
import {verifyProof} from './verify.ts'

test('public API serves pinned proofs and rejects writes, malformed and absent indices', t => {
  const dir = mkdtempSync(join(tmpdir(), 'read-'))
  const log = new Ledger(dir)
  t.after(() => { log.close(); rmSync(dir,{recursive:true,force:true}) })
  const get = (p:string) => read(log,'GET',p)
  assert.equal(read(log,'POST','/v1/checkpoint')[0],405)
  assert.deepEqual(get('/healthz'), [200, {ready:true}])
  assert.equal(get('/v1/inclusion/0/0')[0],404)
  assert.equal(get('/v1/checkpoint/9007199254740992')[0],404)
  assert.equal(get('/v1/inclusion/-1/0')[0],404)
  assert.equal(get('/signing.pem')[0],404)
  assert.deepEqual(get('/'),[200,log.checkpoint(0)])
  log.append('one',{index:1})
  log.append('two',{index:2})
  assert.deepEqual(get('/v1/checkpoint'), [200,log.checkpoint()])
  assert.deepEqual(get('/'),get('/v1/checkpoint'))
  assert.deepEqual(get('/v1/key'), [200,{publicKey:log.publicKey}])
  for (const path of ['/v1/inclusion/0/1','/v1/consistency/1/2']) {
    const [status, proof] = get(path)
    assert.equal(status,200)
    assert.equal(verifyProof(proof as ReturnType<Ledger['inclusion']>, log.publicKey),true)
  }
})

test('search preserves signed bytes and uses an exclusive index cursor across appends', t => {
  const dir = mkdtempSync(join(tmpdir(), 'page-'))
  const log = new Ledger(dir)
  t.after(() => { log.close(); rmSync(dir,{recursive:true,force:true}) })
  const get = (query:string) => read(log, 'GET', '/v1/entries' + query)
  const empty = [200, {entries:[], nextBefore:null}]
  assert.deepEqual(get(''), empty)
  for (const id of ['match_1', 'second', 'MATCH_2', 'fourth']) log.append(id, {id})
  const item = (index:number) => ({index, entry:log.inclusion(index,index+1).entry})
  assert.deepEqual(get(''), [200, {entries:[item(3),item(2),item(1),item(0)], nextBefore:null}])
  assert.deepEqual(get('?limit=1&q=Match'), [200, {entries:[item(2)], nextBefore:2}])
  log.append('match_3', 3)
  assert.deepEqual(get('?before=2&limit=1&q=match'), [200, {entries:[item(0)], nextBefore:null}])
  assert.deepEqual(get('?before=0'), empty)
  assert.deepEqual(get('?q=%25'), empty)
  for (const invalid of ['q=x&q=y', 'q=%00', 'q='+'a'.repeat(257), 'foo=2', 'limit=101',
      'limit=0', 'limit=1.5', 'before=-1', 'before=9007199254740992', 'limit=1&limit=2']) {
    assert.equal(get('?'+invalid)[0], 400, invalid)
  }
})

test('only explicit browser routes and flat Vite assets may select files', () => {
  assert.equal(webFile('/', '*/*'), undefined)
  assert.equal(webFile('/?q=test', 'text/html,application/xhtml+xml'), 'index.html')
  assert.equal(webFile('/', 'text/html;q=0, application/json'), undefined)
  assert.equal(webFile('/explorer/', '*/*'), 'index.html')
  assert.equal(webFile('/assets/latin-500.D4ab.woff2','*/*'), 'assets/latin-500.D4ab.woff2')
  assert.equal(webFile('/assets/index-Ddf4_3.js?v=1', '*/*'), 'assets/index-Ddf4_3.js')
  for (const path of ['/v1/key','/signing.pem','/assets/../../signing.pem','/assets/%2e%2e%2flog.sqlite',
      '/assets/../ledger.js','/assets/log.sqlite','/assets/a.js.map','//explorer/']) {
    assert.equal(webFile(path, 'text/html'), undefined, path)
  }
})

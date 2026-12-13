import test from 'node:test'
import assert from 'node:assert/strict'
import {readEvent, safeLink, validPage, recordRoute} from './display.ts'

const field = {label: {zh: '来源', en: 'Origin'}, value: '<b>archive</b>', href:'https://example.org/a?b=2'}
const data = {schemaVersion:1, type:'archive', relatedId:'old', presentation:{title:'Event', subtitle:'source', fields:[field]}}
const envelope = (value: unknown) => JSON.stringify({id:'plugin:1',recordedAt:'2026-12-01T10:00:00.000Z',data:value})

test('a new source supplies its own bilingual field labels and text', () => {
  const parsed = readEvent(envelope(data))
  assert.equal(parsed.id,'plugin:1')
  assert.equal(parsed.at,'2026-12-01 10:00:00 UTC')
  assert.equal(parsed.details?.relatedId,'old')
  assert.deepEqual(parsed.details?.presentation, data.presentation)
})

test('unknown versions and incomplete data fall back to the original identifier', () => {
  for (const invalid of [null,{}, {...data,schemaVersion:2},{...data,type:7},
    {...data,presentation:{...data.presentation,title:' '}},
    {...data,presentation:{...data.presentation,fields:[null]}}]) {
    const value = readEvent(envelope(invalid))
    assert.equal(value.id,'plugin:1')
    assert.equal(value.details,undefined)
  }
  assert.equal(readEvent('plain bytes').details,undefined)
})

test('only absolute HTTPS targets without credentials become links', () => {
  assert.equal(safeLink(field.href)?.host,'example.org')
  for (const unsafe of ['http://example.org', 'https://user:pw@example.org', '//host',
    '/path', 'javascript:alert(0)', 'data:text/html,test', 'https://', undefined]) {
    assert.equal(safeLink(unsafe),undefined)
  }
})

test('bad cursors and malformed rows never replace the page', () => {
  const page = {entries:[{index:7,entry:'event'}], nextBefore:7}
  assert.ok(validPage(page,8))
  assert.ok(validPage({entries:[],nextBefore:null},0))
  assert.ok(!validPage({...page,nextBefore:9},8))
  assert.ok(!validPage(page,7))
  assert.ok(!validPage({entries:[{}],nextBefore:null},8))
})

test('links must select an existing index within their pinned size', () => {
  assert.deepEqual(recordRoute('#record/2/7'),{index:2,size:7})
  for (const hash of ['#record/1/1','#record/0/0','#record/1/9007199254740992','#records']) {
    assert.equal(recordRoute(hash),undefined)
  }
})

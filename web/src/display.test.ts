import test from 'node:test'
import assert from 'node:assert/strict'
import {readEvent, localTime, safeLink, validPage, recordRoute, eventPage, groupId, type Page} from './display.ts'

const field = {label: {zh: '来源', en: 'Origin'}, value: '<b>archive</b>', href:'https://example.org/a?b=2'}
const data = {schemaVersion:1, type:'archive', relatedId:'old', presentation:{title:'Event', subtitle:'source', fields:[field]}}
const envelope = (value: unknown) => JSON.stringify({id:'plugin:1',recordedAt:'2026-12-01T10:00:00.000Z',data:value})

const base = (index:number,id:string) => ({index,entry:JSON.stringify({id,data:{}})})
const observed = (index:number,relatedId:string,value='A') => ({index,entry:JSON.stringify({
  id:relatedId+':observed:'+index.toString(16).padStart(64,'0'),
  data:{...data,relatedId,presentation:{...data.presentation,fields:[{...field,value}]}}
})})

test('one latest match per receipt, with every observation still reachable in history', async()=>{
  const id='plugin:1'
  const rows=[observed(5,id),observed(4,'plugin:10'),observed(3,id,'B'),observed(2,id),base(1,id)]
  const read=async()=>({entries:rows,nextBefore:null})
  const page=await eventPage(6,read,[])
  assert.deepEqual(page.entries,[rows[0],rows[1]])
  const history=await eventPage(6,read,[],id)
  assert.deepEqual(history.entries,[rows[0],rows[2],rows[3],rows[4]])
  const old=await eventPage(6,async()=>({entries:[rows[2]],nextBefore:null}),[])
  assert.deepEqual(old.entries,[rows[2]])
})

test('older pages skip prior groups, cross duplicate-only pages and retain retry cursors',async()=>{
  const calls:number[]=[]
  const prior=['plugin:1']
  const read=async(before:number):Promise<Page>=>{
    calls.push(before)
    if (before===4) return {entries:[observed(3,prior[0]),base(2,prior[0])],nextBefore:2}
    if (before===2) return {entries:[base(1,'plugin:2')],nextBefore:1}
    throw Error('unexpected read')
  }
  const page=await eventPage(4,read,prior)
  assert.deepEqual(calls,[4,2])
  assert.deepEqual(page,{entries:[base(1,'plugin:2')],nextBefore:1})
  await assert.rejects(eventPage(4,async b=>b===4?read(b):Promise.reject(Error('offline')),prior),/offline/)
  assert.deepEqual(prior,['plugin:1'])
  assert.deepEqual(await eventPage(4,read,prior),page)
})

test('unknown versions, broken links and missing identifiers cannot hide a receipt',async()=>{
  const id='plugin:1'
  const unknown=JSON.parse(observed(5,id).entry)
  unknown.data.schemaVersion=2
  const long='plugin:'+'x'.repeat(248)
  const entries=[observed(7,long),base(6,long),{index:5,entry:JSON.stringify(unknown)},
    {index:4,entry:JSON.stringify({id:'foreign:other',data:{...data,relatedId:id}})},
    {index:3,entry:'invalid'},{index:2,entry:'{}'},base(1,id)]
  const page=await eventPage(6,async()=>({entries,nextBefore:null}),[])
  assert.deepEqual(page.entries,entries)
  assert.equal(groupId(readEvent(entries[2].entry)),unknown.id)
})

test('a full descending page costs one read and tracks only distinct arrivals',async t=>{
  const entries=Array.from({length:20},(_,i)=>{
    const id='plugin:'+Math.floor(i/3)
    return i%3===2?base(99-i,id):observed(99-i,id,'x'.repeat(4096))
  })
  let calls=0
  const read=async()=>{calls++;return {entries,nextBefore:80}}
  const page=await eventPage(100,read,[])
  assert.deepEqual(page.entries.map(r=>r.index),[99,96,93,90,87,84,81])
  assert.equal(page.nextBefore,80)
  assert.equal(calls,1)
  const start=performance.now()
  for(let i=0;i<100;i++) await eventPage(100,read,[])
  t.diagnostic('100 pages of 20 rows, '+Buffer.byteLength(JSON.stringify(entries))+' bytes/page, '+
    (performance.now()-start).toFixed(2)+' ms total for grouping without network or rendering')
})

test('a new source supplies its own bilingual field labels and text', () => {
  const parsed = readEvent(envelope(data))
  assert.equal(parsed.id,'plugin:1')
  assert.equal(parsed.at,'2026-12-01T10:00:00.000Z')
  assert.equal(parsed.details?.relatedId,'old')
  assert.deepEqual(parsed.details?.presentation, data.presentation)
})

test('use the viewer offset at the event, including midnight and repeated hours', t => {
  const tz=process.env.TZ
  t.after(()=>{if (tz===undefined) delete process.env.TZ; else process.env.TZ=tz})
  process.env.TZ='Asia/Singapore'
  const value='2026-12-02T16:09:59.523Z'
  const expected='2026-12-03 00:09:59 UTC+08:00'
  assert.equal(localTime(value),expected)
  for (const key of ['publishedAt','pullRequestCreatedAt','acceptedSolution.pullRequestCreatedAt']) {
    assert.equal(localTime({...field,key,value}),expected)
  }
  assert.equal(localTime({...field,key:'source',value}),undefined)
  assert.equal(localTime({...field,key:'lookAt',value}),undefined)
  assert.equal(localTime({...field,value}),undefined)
  process.env.TZ='Asia/Kathmandu'
  assert.equal(localTime('2026-01-01T00:30:00+08:00'),'2025-12-31 22:15:00 UTC+05:45')
  process.env.TZ='America/New_York'
  assert.equal(localTime('2026-11-01T05:30:00Z'),'2026-11-01 01:30:00 UTC-04:00')
  assert.equal(localTime('2026-11-01T06:30:00Z'),'2026-11-01 01:30:00 UTC-05:00')
})

test('invalid or ambiguous values stay available as original text',()=>{
  for (const value of ['','未知 / Unknown','2026-02-29T10:00:00Z','2026-12-01',
    '2026-12-01T00:00:00','2026-12-01T24:00:00Z','2026-12-01T12:00:00+08:60']) {
    assert.equal(localTime(value),undefined)
    assert.equal(localTime({...field,key:'publishedAt',value}),undefined)
    assert.equal(readEvent(JSON.stringify({recordedAt:value})).at,value)
  }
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

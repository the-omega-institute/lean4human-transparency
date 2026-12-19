import test from 'node:test'
import assert from 'node:assert/strict'
import {advance, coverage, subscribe, validHistory, visiblePage, type Frame} from './live.ts'
import {eventPage} from './display.ts'

const checkpoint={size:7,root:'a'.repeat(64)}
const next={size:8,root:'b'.repeat(64)}
const pending={...checkpoint,calendar:'https://example.org',status:'pending' as const}
const upgraded={...pending,status:'upgraded' as const}
const best={...upgraded,bitcoinHeights:[980777,980778]}
const newest={...pending,...next,bitcoinHeights:[]}

test('coverage partitions the log by cumulative prefixes, not the number of receipts',()=>{
  const cp={...next,size:10}
  assert.deepEqual(coverage(cp,newest,best),{covered:7,waiting:1,unsent:2})
  assert.deepEqual(coverage(cp,null,null),{covered:0,waiting:0,unsent:10})
  assert.deepEqual(coverage(cp,newest,null),{covered:0,waiting:8,unsent:2})
  assert.deepEqual(coverage(checkpoint,best,best),{covered:7,waiting:0,unsent:0})
  assert.equal(coverage(next,{...newest,root:checkpoint.root},best),null)
  assert.equal(coverage(checkpoint,newest,best),null)
  assert.equal(coverage(cp,null,best),null)
  assert.equal(coverage(cp,best,null),null)
  assert.equal(coverage(cp,pending,best),null)
  assert.equal(coverage(cp,best,{...best,root:next.root}),null)
})

test('the newest Bitcoin path may be outside the displayed page',()=>{
  const empty={anchors:[],latestBitcoin:null,nextBefore:null}
  const first={anchors:[newest],latestBitcoin:best,nextBefore:8}
  const older={anchors:[best],latestBitcoin:best,nextBefore:null}
  assert.ok(validHistory(empty))
  assert.ok(validHistory(first))
  assert.ok(validHistory(older,8))
  assert.ok(validHistory({...older,anchors:[{...newest,size:5}]},7))
  assert.equal(validHistory(older,7),false)
  for (const bad of [null,{}, {...first,nextBefore:null},{...first,nextBefore:7},
    {...first,anchors:[]},{...older,latestBitcoin:null},{...older,latestBitcoin:newest},
    {...older,anchors:[best,newest]},{...older,anchors:[best,best]},
    {...older,anchors:[{...best,root:next.root}]},{...older,anchors:[{...best,bitcoinHeights:[]}]},
    {...older,anchors:[{...best,bitcoinHeights:['980777']}]},{...older,anchors:[{...best,bitcoinHeights:[-1]}]},
    {...first,anchors:[{...newest,bitcoinHeights:[1]}]}]) assert.ok(!validHistory(bad))
})

test('older proof upgrades change history even when the newest receipt stays pending',()=>{
  const latest={...pending,...next,historyVersion:2}
  const first={checkpoint:next,anchor:latest}
  const changed=advance(first,{anchor:{...latest,historyVersion:3}})
  assert.equal(changed.anchor?.historyVersion,3)
  assert.equal(advance(changed,first),changed)
  assert.equal(advance(changed,{anchor:{...latest,root:checkpoint.root,historyVersion:4}}),changed)
  const complete=advance(changed,{anchor:{...latest,status:'upgraded',historyVersion:4}})
  assert.equal(complete.anchor?.status,'upgraded')
  assert.equal(advance(complete,{anchor:{...latest,historyVersion:5}}),complete)
})

test('a receipt and two new observations announce one row and pin the original bytes',async()=>{
  const id='test:receipt'
  const data={schemaVersion:1,type:'observed',relatedId:id,presentation:{title:'T',subtitle:'',fields:[]}}
  const entries=[9,8].map(index=>({index,entry:JSON.stringify({
    id:id+':observed:'+String(index).repeat(64),data
  })}))
  entries.push({index:7,entry:JSON.stringify({id})})
  const previous={at:checkpoint,page:{entries:[{index:6,entry:'original'}],nextBefore:null}}
  const view={at:{...next,size:10},previous}
  const page=await eventPage(10,async()=>({entries,nextBefore:null}),[])
  assert.equal(visiblePage(view,page).newCount,1)
  assert.deepEqual(visiblePage(view,page,7),{...previous,newCount:0,updatedCount:0})
  const seen={at:next,page:{entries:[entries[2]],nextBefore:null}}
  const update=visiblePage({...view,previous:seen},page)
  assert.equal(update.newCount,0)
  assert.equal(update.updatedCount,1)
  const mixed=visiblePage({...view,previous:seen},{
    entries:[...page.entries,{index:8,entry:JSON.stringify({id:'test:another'})}],nextBefore:null
  })
  assert.equal(mixed.newCount,1)
  assert.equal(mixed.updatedCount,1)
})

test('only new matches from an automatic refresh animate, even across a burst',()=>{
  const previous={at:checkpoint,page:{entries:[{index:6,entry:'old'}],nextBefore:null}}
  const latest={size:11,root:'c'.repeat(64)}
  const page={entries:[{index:10,entry:'new'},{index:7,entry:'new'},...previous.page.entries],nextBefore:null}
  const view={at:latest,previous}
  const initial=visiblePage({at:latest},page)
  assert.equal(initial.newCount,0)
  const refreshed=visiblePage(view,page)
  assert.equal(refreshed.at,latest)
  assert.equal(refreshed.page,page)
  assert.equal(refreshed.newCount,2)
  assert.equal(visiblePage(view,previous.page).newCount,0)
  for (const result of [visiblePage(view,undefined),visiblePage(view,page,checkpoint.size)]) {
    assert.equal(result.page,previous.page)
    assert.equal(result.at,checkpoint)
    assert.equal(result.newCount,0)
  }
})

test('a checkpoint is immediately visible and the receipt can advance independently',()=>{
  const first=advance({},{checkpoint,anchor:null})
  assert.deepEqual(first,{checkpoint,anchor:null})
  const received=advance(first,{checkpoint,anchor:pending})
  assert.equal(received.anchor,pending)
  const newer=advance(received,{checkpoint:next})
  assert.deepEqual(newer,{checkpoint:next,anchor:pending})
  const latest=advance(newer,{checkpoint:next,anchor:upgraded})
  assert.deepEqual(latest,{checkpoint:next,anchor:upgraded})
  for (const stale of [{checkpoint},{anchor:null},{anchor:pending},{checkpoint:next,anchor:upgraded},
    {checkpoint:{...next,root:checkpoint.root}},{anchor:{...upgraded,size:6}}]) {
    assert.equal(advance(latest,stale),latest)
  }
  assert.equal(advance(latest,{anchor:{...pending,...next}}).anchor?.status,'pending')
})

class Socket {
  onmessage:WebSocket['onmessage']=null
  onclose:WebSocket['onclose']=null
  closed=false
  push(data:string) {this.onmessage?.call(this as unknown as WebSocket,new MessageEvent('message',{data}))}
  close() {
    this.closed=true
    this.onclose?.call(this as unknown as WebSocket,new Event('close') as CloseEvent)
  }
}

test('reconnect backs off, catches up from the new snapshot, and stops on local verification',t=>{
  t.mock.timers.enable({apis:['setTimeout']})
  const sockets:Socket[]=[]
  const frames:Frame[]=[]
  const stop=subscribe(frame=>frames.push(frame),()=>{
    const socket=new Socket()
    sockets.push(socket)
    return socket
  })
  sockets[0].close()
  t.mock.timers.tick(999)
  assert.equal(sockets.length,1)
  t.mock.timers.tick(1)
  sockets[1].close()
  t.mock.timers.tick(1999)
  assert.equal(sockets.length,2)
  t.mock.timers.tick(1)
  const snapshot={checkpoint:next,anchor:pending}
  sockets[2].push(JSON.stringify(snapshot))
  assert.deepEqual(frames,[snapshot])
  sockets[2].close()
  t.mock.timers.tick(1000)
  stop()
  assert.ok(sockets[3].closed)
  sockets[3].push(JSON.stringify(snapshot))
  t.mock.timers.tick(60000)
  assert.equal(sockets.length,4)
  assert.deepEqual(frames,[snapshot])
})

test('invalid snapshots never replace valid data and leaving during backoff cancels retry',t=>{
  t.mock.timers.enable({apis:['setTimeout']})
  let attempts=0
  const socket=new Socket()
  const stop=subscribe(()=>assert.fail('invalid frame'),()=>{attempts++;return socket})
  for (const frame of ['{','null',JSON.stringify({checkpoint}),
    JSON.stringify({checkpoint:{size:-1,root:next.root},anchor:null}),
    JSON.stringify({checkpoint,anchor:{...pending,status:'verified'}})]) socket.push(frame)
  socket.close()
  stop()
  t.mock.timers.tick(60000)
  assert.equal(attempts,1)
})

test('an unavailable socket constructor backs off up to 30 seconds',t=>{
  t.mock.timers.enable({apis:['setTimeout']})
  let attempts=0
  const stop=subscribe(()=>assert.fail('unexpected frame'),()=>{
    attempts++
    throw Error('offline')
  })
  for (const seconds of [1,2,4,8,16,30,30]) {
    const before=attempts
    t.mock.timers.tick(seconds*1000-1)
    assert.equal(attempts,before)
    t.mock.timers.tick(1)
    assert.equal(attempts,before+1)
  }
  stop()
  t.mock.timers.tick(60000)
  assert.equal(attempts,8)
})

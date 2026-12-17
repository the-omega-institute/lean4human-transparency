import {validCheckpoint, type Checkpoint} from './verify.ts'
import {groupId,readEvent,type Page} from './display.ts'

export type Anchor = Checkpoint & {calendar:string,status:'pending'|'upgraded'}
export type Frame = {checkpoint:Checkpoint,anchor:Anchor|null}
export type Listing = {at:Checkpoint,previous?:{at:Checkpoint,page:Page}}

// A reader can pin a row while its replacement page is still in flight.
export function visiblePage(view:Listing,page?:Page,pinnedSize?:number) {
  const previous=view.previous
  if (previous && (!page || pinnedSize===previous.at.size)) return {...previous,newCount:0,updatedCount:0}
  let newCount=0,updatedCount=0
  if (previous && page) {
    const shown=new Set(previous.page.entries.map(row=>groupId(readEvent(row.entry))).filter(Boolean))
    for (const row of page.entries) {
      if (row.index<previous.at.size) break
      if (shown.has(groupId(readEvent(row.entry)))) updatedCount++
      else newCount++
    }
  }
  return {at:view.at,page,newCount,updatedCount}
}

export function validAnchor(value:unknown):value is Anchor {
  return validCheckpoint(value) && value.size>0 &&
    'calendar' in value && typeof value.calendar==='string' &&
    'status' in value && (value.status==='pending' || value.status==='upgraded')
}

// HTTP reads and the socket can finish in either order. A receipt can advance
// without a new checkpoint and must not regress when a slower read arrives.
export function advance(current:Partial<Frame>,update:Partial<Frame>):Partial<Frame> {
  let {checkpoint,anchor}=current
  const next=update.anchor
  if (update.checkpoint && (!checkpoint || update.checkpoint.size>checkpoint.size)) checkpoint=update.checkpoint
  if (anchor===undefined || (next && (!anchor || next.size>anchor.size ||
    (next.size===anchor.size && next.root===anchor.root && anchor.status==='pending' && next.status==='upgraded')))) {
    anchor=next
  }
  return checkpoint===current.checkpoint && anchor===current.anchor ? current : {checkpoint,anchor}
}

type Socket=Pick<WebSocket,'onmessage'|'onclose'|'close'>
const openSocket = () => new WebSocket((location.protocol==='https:'?'wss://':'ws://')+location.host+'/v1/ws')

export function subscribe(receive:(frame:Frame)=>void, open:()=>Socket=openSocket, disconnected?:()=>void) {
  let socket:Socket|undefined
  let retry:ReturnType<typeof setTimeout>|undefined
  let delay=1000
  function reconnect() {
    socket=undefined
    disconnected?.()
    retry=setTimeout(connect,delay)
    delay=Math.min(delay*2,30000)
  }
  function connect() {
    try { socket=open() } catch { reconnect(); return }
    socket.onclose=reconnect
    socket.onmessage=event=>{
      let frame:unknown
      try {frame=JSON.parse(event.data)} catch {return}
      if (!frame || typeof frame!=='object' || !('checkpoint' in frame) || !validCheckpoint(frame.checkpoint) ||
        !('anchor' in frame) || !(frame.anchor===null || validAnchor(frame.anchor))) return
      delay=1000
      receive({checkpoint:frame.checkpoint,anchor:frame.anchor})
    }
  }
  connect()
  return ()=>{
    clearTimeout(retry)
    if (socket) {
      socket.onmessage=socket.onclose=null
      socket.close()
    }
  }
}

import {validCheckpoint, type Checkpoint} from './verify.ts'
import {groupId,readEvent,type Page} from './display.ts'

export type Anchor = Checkpoint & {calendar:string,status:'pending'|'upgraded',historyVersion?:number}
export type Receipt = Anchor & {bitcoinHeights:number[],recordedAt?:string|null}
export type HistoryPage = {anchors:Receipt[],nextBefore:number|null,latestBitcoin:Receipt|null}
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
    (!('historyVersion' in value) || (Number.isSafeInteger(value.historyVersion) && Number(value.historyVersion)>=0)) &&
    'calendar' in value && typeof value.calendar==='string' &&
    'status' in value && (value.status==='pending' || value.status==='upgraded')
}

function validReceipt(value:unknown):value is Receipt {
  return validAnchor(value) && 'bitcoinHeights' in value && Array.isArray(value.bitcoinHeights) &&
    (value.status==='upgraded')===(value.bitcoinHeights.length>0) &&
    value.bitcoinHeights.every(h=>Number.isSafeInteger(h) && h>=0) &&
    (!('recordedAt' in value) || value.recordedAt==null || typeof value.recordedAt==='string')
}

export function validHistory(value:unknown,before?:number):value is HistoryPage {
  if (!value || typeof value!=='object' || !('anchors' in value) || !Array.isArray(value.anchors) ||
      value.anchors.length>20 || !('latestBitcoin' in value) || !('nextBefore' in value)) return false
  const {anchors,latestBitcoin:best,nextBefore}=value
  if (best!==null && (!validReceipt(best) || best.status!=='upgraded')) return false
  let upper=before ?? Infinity
  for (const row of anchors) {
    if (!validReceipt(row) || row.size>=upper) return false
    if (row.status==='upgraded' && (!best || row.size>best.size)) return false
    if (best && row.size===best.size && (row.root!==best.root || row.status!=='upgraded' ||
        row.bitcoinHeights.join()!==best.bitcoinHeights.join())) return false
    upper=row.size
  }
  if (nextBefore!==null && (!anchors.length || nextBefore!==upper || upper<=1)) return false
  // The largest Bitcoin receipt can be on a different page, but never in a gap.
  return !best || best.size>=(before ?? Infinity) || (nextBefore!==null && best.size<upper) ||
    anchors.some(row=>row.size===best.size)
}

export function coverage(cp:Checkpoint,latest:Anchor|null,best:Receipt|null) {
  const received=latest?.size ?? 0
  const covered=best?.size ?? 0
  if (covered>received || received>cp.size ||
      (received===cp.size && latest && latest.root!==cp.root) ||
      (latest && (latest.status==='upgraded')!==(covered===received)) ||
      (best && latest && covered===received && best.root!==latest.root)) return null
  return {covered,waiting:received-covered,unsent:cp.size-received}
}

// HTTP reads and the socket can finish in either order. A receipt can advance
// without a new checkpoint and must not regress when a slower read arrives.
export function advance(current:Partial<Frame>,update:Partial<Frame>):Partial<Frame> {
  let {checkpoint,anchor}=current
  const next=update.anchor
  if (update.checkpoint && (!checkpoint || update.checkpoint.size>checkpoint.size)) checkpoint=update.checkpoint
  if (anchor===undefined || (next && (!anchor || next.size>anchor.size ||
    (next.size===anchor.size && next.root===anchor.root &&
      ((anchor.status==='pending' && next.status==='upgraded') ||
       (next.status===anchor.status && (next.historyVersion ?? 0)>(anchor.historyVersion ?? 0))))))) {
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

export type Field = {label:{zh:string,en:string}, value:string, href?:string}
type Details = {
  type:string, relatedId?:string,
  presentation:{title:string,subtitle:string,fields:Field[]}
}
type EventView = {id:string, at:string, details?:Details}
export type Page = {entries:{index:number,entry:string}[],nextBefore:number|null}

const text = (value:unknown):value is string => typeof value==='string'
const object = (value:unknown):value is Record<string,unknown> =>
  value !== null && typeof value==='object' && !Array.isArray(value)

function supported(data:unknown):data is Details {
  if (!object(data) || data.schemaVersion!==1 || !text(data.type) || !data.type.trim() ||
      (data.relatedId!=null && !text(data.relatedId))) return false
  const p=data.presentation
  return object(p) && text(p.title) && !!p.title.trim() && text(p.subtitle) &&
    Array.isArray(p.fields) && p.fields.every(f=>object(f) && object(f.label) &&
      text(f.label.zh) && text(f.label.en) && text(f.value) && (f.href==null || text(f.href)))
}

export function readEvent(entry:string):EventView {
  let value:unknown
  try {value=JSON.parse(entry)} catch {value=null}
  if (!object(value)) return {id:'',at:''}
  return {
    id: text(value.id) ? value.id : '',
    at: text(value.recordedAt) ? value.recordedAt.replace('T',' ').replace(/(?:\.\d+)?Z$/,' UTC') : '',
    details: supported(value.data) ? value.data : undefined
  }
}

export function safeLink(raw?:string):URL|undefined {
  if (!raw) return
  try {
    const url = new URL(raw)
    if (url.protocol==='https:' && url.hostname && !url.username && !url.password) return url
  } catch {return}
}

export function validPage(value:unknown,before:number):value is Page {
  if (!object(value) || !Array.isArray(value.entries)) return false
  let cursor = before
  for (const item of value.entries) {
    if (!object(item) || !text(item.entry) || typeof item.index!=='number' ||
      !Number.isSafeInteger(item.index) || item.index<0 || item.index>=cursor) return false
    cursor=item.index
  }
  return value.nextBefore===null || (value.nextBefore===cursor && cursor>0 && cursor<before)
}

export function recordRoute(hash:string) {
  const m = /^#record\/(0|[1-9]\d*)\/([1-9]\d*)$/.exec(hash)
  if (!m) return
  const index=Number(m[1]), size=Number(m[2])
  if (Number.isSafeInteger(size) && index<size) return {index,size}
}

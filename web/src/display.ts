export type Field = {key?:unknown, label:{zh:string,en:string}, value:string, href?:string}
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
    at: text(value.recordedAt) ? value.recordedAt : '',
    details: supported(value.data) ? value.data : undefined
  }
}

// Only fold Sink::observe links that we can retrieve through the 256-unit search field.
export function groupId({id,details}:EventView):string {
  const related=details?.relatedId
  if (related?.trim() && JSON.stringify(related).length<=256 &&
      /^:observed:[0-9a-f]{64}$/.test(id.slice(related.length)) && id.startsWith(related)) return related
  return id
}

export async function eventPage(before:number,read:(cursor:number)=>Promise<Page>,
                                previous:Iterable<string>,history?:string):Promise<Page> {
  const seen=new Set(previous)
  for (;;) {
    const page=await read(before)
    const entries=page.entries.filter(row=>{
      const id=groupId(readEvent(row.entry))
      if (history!==undefined) return id===history
      if (!id) return true
      if (seen.has(id)) return false
      seen.add(id)
      return true
    })
    // Keep the server's raw cursor even when the last row was folded away.
    if (entries.length || page.nextBefore===null) return {entries,nextBefore:page.nextBefore}
    before=page.nextBefore
  }
}

const pad = (n:number) => String(n).padStart(2,'0')
const timeFields = new Set(['publishedAt','pullRequestCreatedAt','acceptedSolution.pullRequestCreatedAt'])
const instant = /^\d{4}-\d\d-(\d\d)T(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d(?:\.\d+)?(?:Z|[+-](?:[01]\d|2[0-3]):[0-5]\d)$/i

export function localTime(input:string|Field):string|undefined {
  if (!text(input) && (!text(input.key) || !timeFields.has(input.key))) return
  const raw=text(input) ? input : input.value
  const match=instant.exec(raw)
  if (!match) return
  const date=new Date(raw)
  // Date can silently roll February 30 into March. Check the source day before conversion.
  if (!Number.isFinite(date.getTime()) ||
      (Number(match[1])>28 && new Date(raw.slice(0,10)).getUTCDate()!==Number(match[1]))) return
  const offset=-date.getTimezoneOffset()
  const minutes=Math.abs(offset)
  const day=[String(date.getFullYear()).padStart(4,'0'),pad(date.getMonth()+1),pad(date.getDate())].join('-')
  const time=[date.getHours(),date.getMinutes(),date.getSeconds()].map(pad).join(':')
  return day+' '+time+' UTC'+(offset<0?'-':'+')+pad(Math.floor(minutes/60))+':'+pad(minutes%60)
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

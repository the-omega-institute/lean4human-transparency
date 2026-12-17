export type Field = {key?:unknown, label:{zh:string,en:string}, value:string, href?:string}
type Details = {
  type:string, relatedId?:string,
  presentation:{title:string,subtitle:string,fields:Field[]}
}
type EventView = {id:string, at:string, details?:Details, commit?:string, pr?:string}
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

function unique(fields:Field[],key:string) {
  const matches=fields.filter(f=>f.key===key)
  return matches.length===1 ? matches[0] : undefined
}

// The source also records the repository, target and commit in the payload.
// Require agreement before using the shared target as the listing identity.
function submission(event:EventView,data:unknown) {
  if (!object(data)) return
  const key=receiptId(event)
  const parts=/^([^:]+):([1-9]\d*):([a-f0-9]{64}):([a-f0-9]{40})$/.exec(key)
  if (!parts || JSON.stringify(key).length>256) return
  const fields=event.details?.presentation.fields
  if (fields ? key===event.id : data.schemaVersion!==undefined) return
  const get=(name:string,raw=name)=>fields ? unique(fields,name)?.value : data[raw]
  if (parts[2]!==get('repository.id','repositoryId') || parts[3]!==get('target.digest','targetDigest') ||
      parts[4]!==get('proofSha')) return
  const pr=get('pullRequestNumber')
  return {commit:parts[4],pr:text(pr) && /^[1-9]\d*$/.test(pr) ? pr : undefined}
}

export function readEvent(entry:string):EventView {
  let value:unknown
  try {value=JSON.parse(entry)} catch {value=null}
  if (!object(value)) return {id:'',at:''}
  const event={
    id: text(value.id) ? value.id : '',
    at: text(value.recordedAt) ? value.recordedAt : '',
    details: supported(value.data) ? value.data : undefined
  }
  return {...event,...submission(event,value.data)}
}

// Only fold Sink::observe links that we can retrieve through the 256-unit search field.
function receiptId({id,details}:EventView):string {
  const related=details?.relatedId
  if (related?.trim() && JSON.stringify(related).length<=256 &&
      /^:observed:[0-9a-f]{64}$/.test(id.slice(related.length)) && id.startsWith(related)) return related
  return id
}

export function groupId(event:EventView):string {
  const receipt=receiptId(event)
  return event.commit ? receipt.slice(0,-event.commit.length) : receipt
}

export function historyQuery(group:string) {
  // The query is a candidate prefix. eventPage checks the full group on each hit.
  return JSON.stringify(group).slice(0,-1)
}

const acceptedKeys=[
  ['author.login','acceptedSolution.login'],
  ['author.githubId','acceptedSolution.githubId'],
  ['pullRequestCreatedAt','acceptedSolution.pullRequestCreatedAt']
]

export function displayFields(fields:Field[]):Field[] {
  const pr=unique(fields,'pullRequestNumber')
  const accepted=unique(fields,'acceptedSolution.pullRequestNumber')
  if (!pr || !accepted || !/^[1-9]\d*$/.test(pr.value) || pr.value!==accepted.value ||
      !safeLink(pr.href) || pr.href!==accepted.href) return fields
  const omit=new Set([accepted])
  for (const [name,other] of acceptedKeys) {
    const a=unique(fields,name), b=unique(fields,other)
    if (a && b && a.value===b.value && a.href===b.href) omit.add(b)
  }
  return fields.filter(f=>!omit.has(f)).map(f=>f===pr ?
    {...f,label:{zh:'验证及主站采纳的 PR',en:'Verified and site-accepted PR'}} : f)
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

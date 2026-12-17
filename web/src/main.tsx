import {useState, useEffect, useCallback, type ReactNode} from 'react'
import {createRoot} from 'react-dom/client'
import {ArrowLeft, ArrowRight, Check, CircleAlert, Copy, Download, FileCheck2,
  GitCompareArrows, Globe, History, Link2, ListTree, RefreshCw, Search, ShieldCheck,
  X, Fingerprint, FileJson, ChevronRight, Network} from 'lucide-react'
import {leaf, verify, verifySnapshot, validCheckpoint, type Proof, type Checkpoint, type Snapshot, type Step} from './verify.ts'
import {displayFields, eventPage, groupId, historyQuery, readEvent, localTime, recordRoute,
  safeLink, validPage, type Field, type Page} from './display.ts'
import {advance, subscribe, validAnchor, visiblePage, type Anchor, type Frame, type Listing} from './live.ts'
import './style.css'

declare global {
  interface Window { firstReads?:Map<string,Promise<Response|null>> }
}
function language() {
  try { return localStorage.getItem('language') || navigator.language }
  catch { return navigator.language }
}
const zh = language().startsWith('zh')
const t = (cn:string,en:string) => zh ? cn : en
document.documentElement.lang = t('zh-CN','en')
document.title = t('Lean4Human 公开日志','Lean4Human Transparency')
const cut = (s:string, size=8) => s.length <= size*2 ? s : s.slice(0,size)+'…'+s.slice(-size)
type Inclusion = Extract<Proof,{kind:'inclusion'}>

async function request<T>(path:string,signal?:AbortSignal):Promise<T> {
  const early = window.firstReads?.get(path)
  window.firstReads?.delete(path)
  const response = await (early || fetch('/v1/'+path,{signal}))
  if (response?.status===404 && path==='anchors/latest') return null as T
  if (!response?.ok) throw Error('Unable to read '+path)
  const data=await response.json()
  if (path==='checkpoint' && !validCheckpoint(data)) throw Error('Invalid checkpoint')
  if (path==='anchors/latest' && !validAnchor(data)) throw Error('Invalid timestamp')
  if (path.startsWith('entries?') &&
      !validPage(data, Number(new URLSearchParams(path.split('?')[1]).get('before')))) throw Error('Invalid page')
  if (!data) throw Error('Empty response')
  return data
}

function useRead<T>(path:string|null,read=request<T>) {
  const [loaded,set] = useState<{path:string, data?:T, error?:boolean}>()
  const [revision,retry] = useState(0)
  useEffect(()=>{
    if (!path) return
    const ctrl = new AbortController()
    set({path})
    read(path,ctrl.signal).then(data=>{if(!ctrl.signal.aborted)set({path,data})}).catch(()=>{
      if (!ctrl.signal.aborted) set({path,error:true})
    })
    return ()=>ctrl.abort()
  },[path,revision,read])
  const data = path === loaded?.path ? loaded.data : undefined
  const failed = path === loaded?.path && loaded.error
  const pending = failed
    ? <button className="error" onClick={()=>retry(revision+1)}><RefreshCw/>{t('读取失败，重试','Unavailable. Retry')}</button>
    : <span role="status">{t('读取中…','Loading…')}</span>
  return {data,pending,failed,reload:()=>retry(revision+1)}
}

function CopyText({value,label=t('复制','Copy'),icon=<Copy/>}:{value:string,label?:string,icon?:ReactNode}) {
  const [state,set] = useState('')
  const feedback = state==='ok'? t('已复制','Copied') : state==='fail'? t('复制失败','Copy failed') : label
  return <button title={feedback} aria-label={feedback} onClick={async ()=>{
    try { await navigator.clipboard.writeText(value); set('ok') } catch { set('fail') }
    setTimeout(()=>set(''),1800)
  }}>{state==='ok'? <Check/> :state==='fail'?<CircleAlert/>:icon}</button>
}

function save(value:unknown,name:string) {
  const bytes = typeof value==='string' ? value : JSON.stringify(value)
  const link = document.createElement('a')
  link.href = URL.createObjectURL(new Blob([bytes],{type:'application/json'}))
  link.download = name
  link.click()
  setTimeout(()=>URL.revokeObjectURL(link.href),1000)
}

function DownloadFile({value,name,children}:{value:unknown,name:string,children?:ReactNode}) {
  const title = t('下载','Download')+' '+name
  return <button title={title} aria-label={title} onClick={()=>save(value,name)}><Download/>{children}</button>
}

function DownloadHistory({cp}:{cp:Checkpoint}) {
  const [busy,setBusy]=useState(false)
  const [failed,setFailed]=useState(false)
  async function download() {
    setBusy(true)
    setFailed(false)
    const pages:Snapshot[]=[]
    try {
      let start=0
      for (;;) {
        const page=await request<Snapshot>('snapshot/'+cp.size+'?start='+start+'&limit=1000')
        if (page.checkpoint.root!==cp.root || page.checkpoint.size!==cp.size || !Array.isArray(page.entries)) throw Error()
        pages.push(page)
        const next=page.nextStart
        if (next===null) break
        if (!Number.isSafeInteger(next) || next<=start || next>=cp.size || next!==start+page.entries.length) throw Error()
        start=next
      }
      if (!await verifySnapshot(pages,cp)) throw Error()
      save(pages,'history-'+cp.size+'.json')
    } catch {setFailed(true)}
    finally {setBusy(false)}
  }
  return <button disabled={busy} onClick={download} className={failed?'error':''}>
    {failed?<RefreshCw/>:<Download/>}
    {busy?t('校验中…','Checking…'):failed?t('失败，重试','Failed. Retry'):t('完整历史','Full history')}
  </button>
}

function Datum({name,value}:{name:string,value:string}) {
  return <div className="datum"><dt>{name}</dt><dd><code>{value}</code><CopyText value={value}/></dd></div>
}

function Status({valid,pinned=false}:{valid?:boolean,pinned?:boolean}) {
  if (!globalThis.crypto?.subtle) return <p className="error" role="status">{t('浏览器无法核验，请在 HTTPS 下打开。','Verification unavailable. Open over HTTPS.')}</p>
  if (valid===undefined) return <p role="status">{t('本地计算中…','Verifying locally…')}</p>
  return <div role="status" className={'outcome '+(valid?'pass':'fail')}>
    {valid?<ShieldCheck/>:<CircleAlert/>}
    <span>{valid?t('Merkle 校验通过','Merkle verification passed'):t('检查点、原文或证明不匹配','Invalid record, checkpoint or proof')}
    {valid && <small>{pinned?t('与本地保存的历史一致','Matches locally saved history'):t('仅核对本站数据，未对照本地历史','Site data only · no local history compared')}</small>}</span>
  </div>
}

function HistoryView({current}:{current:Checkpoint}) {
  const {size}=current
  const [a,setA] = useState(String(Math.max(0,size-1)))
  const [b,setB] = useState(String(size))
  const valid = [a,b].every(s=>/^(0|[1-9]\d*)$/.test(s)) && +a<=+b && +b<=size
  const [pair,setPair] = useState<{path:string,at:Checkpoint}>()
  const proof = useRead<Proof>(pair?'consistency/'+pair.path:null)
  const [result,setResult] = useState<boolean>()
  const p=proof.data
  useEffect(()=>{
    let active=true
    setResult(undefined)
    if (pair && p?.kind==='consistency' && validCheckpoint(p.previous) && validCheckpoint(p.checkpoint) &&
      p.previous.size+'/'+p.checkpoint.size===pair.path && (p.checkpoint.size!==pair.at.size || p.checkpoint.root===pair.at.root)) {
      verify(p,p.previous).then(steps=>{if (active) setResult(steps!==null)})
        .catch(()=>{if(active)setResult(false)})
    } else if (p) setResult(false)
    return ()=>{active=false}
  },[p,pair])
  return <section className="tool">
    <h1>{t('比较检查点','Compare checkpoints')}</h1>
    <form onSubmit={e=>{e.preventDefault();if(valid)setPair({path:a+'/'+b,at:current})}}>
      <div className="fields">{[a,b].map((v,i)=><label key={i}>
        {i?t('结束规模','End size'):t('起始规模','Start size')}
        <input type="number" min="0" max={size} required value={v} onChange={e=>{
          (i?setB:setA)(e.target.value);setPair(undefined);setResult(undefined)
        }}/>
      </label>)}</div>
      <button className="action" disabled={!valid}><GitCompareArrows/>{t('检查一致性','Check consistency')}</button>
      {!valid && <span className="error">{t('请输入递增的规模，最大为 ','Enter ordered sizes up to ')}{size}</span>}
    </form>
    {pair && (!proof.data ? proof.pending : <>
      <Status valid={result}/>
      {proof.data.kind==='consistency' && validCheckpoint(proof.data.previous) && validCheckpoint(proof.data.checkpoint) && [proof.data.previous,proof.data.checkpoint].map((cp,i)=>
        <div className="line" key={i}><strong>#{cp.size}</strong><code>{cp.root}</code><DownloadFile value={cp} name={'checkpoint-'+cp.size+'.json'}/></div>)}
      <div className="line"><span>{t('新增条目','New records')}　{+b-+a}</span>
      <DownloadFile value={proof.data} name={'consistency-'+a+'-'+b+'.json'}>{t('一致性证明','Consistency proof')}</DownloadFile></div>
    </>)}
  </section>
}

function Trail({steps}:{steps:Step[]}) {
  const [focus,select] = useState(0)
  const step = steps[focus]
  if (!step) return null
  return <div className="trail">
    <div className="line"><b>{t('验证路径','Merkle path')}</b>
      <span>{focus} / {steps.length-1}</span></div>
    <div className="rungs">{steps.map(({left},i)=><button key={i}
      title={i===0?t('叶子','Leaf'):t('第 ','Step ')+i}
      aria-pressed={focus===i} onClick={()=>select(i)}>
      <svg viewBox="0 0 38 68" aria-hidden="true">
        <path d={steps.length===1?'':i===0?'M19 34H38':i===steps.length-1?'M0 34H19':'M0 34H38'}/>
        {i>0 && <><path className="fork" d={'M19 34L5 '+(left?10:58)}/>
        <circle className="sibling" cx={5} cy={left?10:58} r={4}/></>}
        <circle cx={19} cy={34} r={focus===i?8:5}/>
      </svg>
    </button>)}</div>
    <div className="line ends"><span>{t('叶子','Leaf')}</span><span>{t('树根','Root')}</span></div>
    <dl><Datum name={!focus?t('叶子哈希','Leaf hash'):t('节点哈希','Node hash')} value={step.hash}/>
      {step.sibling && <Datum name={step.left?t('左侧兄弟节点','Left sibling'):t('右侧兄弟节点','Right sibling')} value={step.sibling}/>}
    </dl>
  </div>
}

function LocalTime({value}:{value:string|Field}) {
  const raw=typeof value==='string' ? value : value.value
  const label=localTime(value)
  return label ? <time dateTime={raw} title={raw}>{label}</time> : raw
}

function FieldRow({field,verified}:{field:Field,verified:boolean}) {
  const url=verified ? safeLink(field.href) : undefined
  const value=field.value
  return <div className="field">
    <dt>{t(field.label.zh,field.label.en)}</dt>
    <dd>{url ? <a href={url.href} title={url.href} target="_blank" rel="noopener noreferrer">
      <bdi><LocalTime value={field}/></bdi><small><Link2/>{url.host}</small>
    </a> : value.length>120 ? <details>
      <summary><span>{Array.from(value).slice(0,68).join('')}… {t('展开','Show more')}</span>
        <span>{t('收起','Show less')}</span></summary><bdi>{value}</bdi>
    </details> : <bdi><LocalTime value={field}/></bdi>}</dd>
  </div>
}

type PageCursor={before:number,groups:string[]}

function useEvents(size:number,q:string,pages:PageCursor[],history?:string) {
  const before=pages.at(-1)?.before ?? size
  const read=useCallback((_:string,signal?:AbortSignal)=>eventPage(before,cursor=>
    request<Page>('entries?limit=20&before='+cursor+'&q='+encodeURIComponent(q),signal),
    pages.flatMap(page=>page.groups),history),[before,q,pages,history])
  return useRead<Page>(before+'/'+q,read)
}

function Versions({group,size,index}:{group:string,size:number,index:number}) {
  const [pages,setPages]=useState<PageCursor[]>([])
  const {data,pending}=useEvents(size,historyQuery(group),pages,group)
  if (!data) return pending
  const next=data.nextBefore
  return <div className="versions">
    {data.entries.map(row=>{
      const event=readEvent(row.entry)
      return <a key={row.index} href={'#record/'+row.index+'/'+size} aria-current={index===row.index}>
        <code>#{row.index}</code>
        {event.details?.relatedId?t('观察','Observation'):t('原始记录','Original')}
        {event.pr && <span>PR #{event.pr}</span>}
        {event.commit && <code title={event.commit}>{event.commit.slice(0,8)}</code>}
        <LocalTime value={event.at}/>
      </a>
    })}
    {!data.entries.length && <span>{t('未找到记录','No records found')}</span>}
    {!!pages.length && <button onClick={()=>setPages(pages.slice(0,-1))}><ArrowLeft/>{t('较新','Newer')}</button>}
    {next!==null && <button onClick={()=>setPages([...pages,{before:next,groups:[]}])}>{t('较早','Older')}<ArrowRight/></button>}
  </div>
}

function RecordInfo({entry,verified,index,size}:{entry:string,verified:boolean,index:number,size:number}) {
  const event=readEvent(entry)
  const {details,id,at}=event
  const group=groupId(event)
  const [expanded,expand]=useState(false)
  const info=details?.presentation
  return <article className="info">
    {info && <h3>{info.title}</h3>}
    {info?.subtitle && !event.commit && <p>{info.subtitle}</p>}
    {group!==id && <details className="history" onToggle={e=>expand(e.currentTarget.open)}>
      <summary>{event.commit?t('本题提交与历史','Submissions and history'):t('记录历史','Record history')}</summary>
      {expanded && <Versions group={group} index={index} size={size}/>}
    </details>}
    <dl>
      {at && <div className="field"><dt>{t('收录时间','Recorded')}</dt><dd><LocalTime value={at}/></dd></div>}
      {info && displayFields(info.fields).map((field,i)=><FieldRow key={i} field={field} verified={verified}/>)}
      {details && <div className="field"><dt>{t('事件类型','Event type')}</dt><dd><code>{details.type}</code></dd></div>}
      {id && <Datum name={t('事件 ID','Event ID')} value={id}/>}
      {details?.relatedId && <Datum name={t('关联事件 ID','Related event ID')} value={details.relatedId}/>}
    </dl>
    {!details && <pre>{entry}</pre>}
  </article>
}

function Detail({index,size,current,expected,close}:{index:number,size:number,current:Checkpoint,expected?:string,close:()=>void}) {
  const {data,pending} = useRead<Inclusion>('inclusion/'+index+'/'+size)
  const [steps,set] = useState<Step[]|null>()
  const [tab,show] = useState<'details'|'path'|'raw'>('details')
  const matches=data?.kind==='inclusion' && data.index===index && validCheckpoint(data.checkpoint) &&
    data.checkpoint.size===size && typeof data.entry==='string' && (expected===undefined || expected===data.entry)
  useEffect(()=>{
    let active=true
    set(undefined)
    if (matches && data) {
      Promise.all([verify(data,size===current.size?current:data.checkpoint),leaf(data.entry)]).then(([path,hash])=>{
        if(active)set(path && [{hash,left:false,sibling:''},...path])
      }).catch(()=>{if(active)set(null)})
    }
    return ()=>{active=false}
  },[matches,data,current,size])
  const valid=data && !matches?false:steps===undefined?undefined:steps!==null
  const entry=expected ?? (matches?data?.entry:undefined)
  const link = location.origin+'/explorer/#record/'+index+'/'+size
  return <section className="details">
    <div className="line"><h2>{t('记录','Record')} #{index}</h2>
      <div className="actions">
        <CopyText value={link} label={t('复制固定链接','Copy permanent link')} icon={<Link2/>}/>
        {data && <DownloadFile name={'inclusion-'+index+'-'+size+'.json'} value={data}>{t('证明','Proof')}</DownloadFile>}
        <button className="mobile" title={t('返回列表','Back to list')} onClick={close}><X/></button>
      </div></div>
    {data?<Status valid={valid}/>:pending}
    {entry!==undefined && <>
      <div className="line"><div className="segments">
        <button aria-pressed={tab==='details'} onClick={()=>show('details')}><ListTree/>{t('详情','Details')}</button>
        <button aria-pressed={tab==='path'} onClick={()=>show('path')}><Network/>{t('包含证明','Inclusion')}</button>
        <button aria-pressed={tab==='raw'} onClick={()=>show('raw')}><FileJson/>{t('原文','Raw JSON')}</button>
      </div><code>#{size}</code></div>
      {tab==='details' && <RecordInfo entry={entry} verified={valid===true} index={index} size={size}/>}
      {tab==='raw' && <><pre>{entry}</pre><DownloadFile name={'entry-'+index+'.json'} value={entry}>{t('下载原文','Download original')}</DownloadFile></>}
      {tab==='path' && valid && steps && data && <><Trail steps={steps}/>
        <dl><Datum name={t('检查点树根','Checkpoint root')} value={data.checkpoint.root}/></dl></>}
    </>}
  </section>
}

function Records({latest,anchor}:{latest:Checkpoint,anchor:string}) {
  const [text,edit] = useState('')
  const [q,search] = useState('')
  const [pages,setPages] = useState<PageCursor[]>([])
  const [view,show] = useState<Listing>({at:latest})
  const {data:page,pending,failed} = useEvents(view.at.size,q,pages)
  const pinned = recordRoute(anchor)
  // Finish the current page before jumping to the newest checkpoint. Keep the
  // displayed rows and their proof size together while the next request runs.
  useEffect(()=>{
    if (!pages.length && !pinned && latest.size>view.at.size && (page || failed)) {
      show({at:latest,previous:page?{at:view.at,page}:view.previous})
    }
  },[pages,pinned,latest,page,failed,view])
  const {at,page:data,newCount,updatedCount}=visiblePage(view,page,pinned?.size)
  const index = pinned?.index ?? data?.entries[0]?.index
  const size = pinned?.size ?? at.size
  const selected = data?.entries.find(row=>row.index===index)
  const navigate = (stack:PageCursor[],checkpoint:Checkpoint) => {
    show({at:checkpoint})
    setPages(stack)
    location.hash='records'
  }
  const reset = () => navigate([],latest)
  return <div className={'records '+(pinned?'open':'')}>
    <section className="listing">
      <form className="search" onSubmit={e=>{e.preventDefault();search(text.trim());reset()}}>
        <Search/><input value={text} maxLength={256} type="search" placeholder={t('搜索标题、事件 ID 或原文','Search title, event ID or content')}
         aria-label={t('搜索记录','Search records')} onChange={e=>edit(e.target.value)}/>
        {(text || q) && <button type="button" title={t('清除','Clear')} onClick={()=>{edit('');search('');reset()}}><X/></button>}
        <button type="submit" className="action">{t('搜索','Search')}</button>
      </form>
      <div className="line tablehead"><h2>{q?t('搜索结果','Results'):t('事件记录','Records')}</h2>
        <div className="actions"><button title={t('上一页','Previous page')} disabled={!pages.length}
          onClick={()=>navigate(pages.slice(0,-1),pages.length===1?latest:at)}><ArrowLeft/></button>
          {pages.length+1}
          <button title={t('下一页','Next page')} disabled={!data?.nextBefore}
            onClick={()=>{if(data?.nextBefore)navigate([...pages,{
              before:data.nextBefore,groups:data.entries.map(row=>groupId(readEvent(row.entry)))
            }],at)}}><ArrowRight/></button></div>
      </div>
      <span className="announce" role="status">
        {newCount>0 && t(`列表新增 ${newCount} 条记录。`,`${newCount} new ${newCount===1?'record':'records'} shown. `)}
        {updatedCount>0 && t(`列表更新 ${updatedCount} 条记录。`,`${updatedCount} ${updatedCount===1?'record':'records'} updated.`)}
      </span>
      {failed && data && !pinned && pending}
      {!data ? pending : !data.entries.length?<p>{pages.length?t('已显示全部事件','All events shown'):
        q?t('无匹配记录','No matching records'):t('尚未收录事件','No entries yet')}</p>:
        <div className="rows">{data.entries.map((row,i)=>{
          const event = readEvent(row.entry)
          const info=event.details?.presentation
          const title=info?.title || event.id || t('原始记录','Raw entry')
          return <a className={i<newCount+updatedCount?'record arrived':'record'} aria-current={row.index===index} key={row.index}
             href={'#record/'+row.index+'/'+at.size}>
            <code>#{row.index}</code>
            <span className="subject"><b title={title}>{title}</b>
              <small>{info?.subtitle && <span title={info.subtitle}>{info.subtitle}</span>}<LocalTime value={event.at}/></small></span>
            <ChevronRight/>
          </a>
        })}</div>}
    </section>
    {index!==undefined && <Detail key={index+'/'+size} index={index} size={size} current={at} expected={selected?.entry} close={()=>{location.hash='records'}}/>}
  </div>
}

async function savedAnchor(data:unknown) {
  if (validCheckpoint(data)) return data
  const cp=Array.isArray(data)?data[0]?.checkpoint:(data as Snapshot)?.checkpoint
  if (!validCheckpoint(cp) || !await verifySnapshot(data,cp)) throw Error('Invalid saved history')
  return cp
}

function Local() {
  const [proof,setProof] = useState<File>()
  const [prior,setPrior] = useState<File>()
  const [result,set] = useState<string|null>()
  const [busy,setBusy] = useState(false)
  return <section className="tool"><h1>{t('离线核验','Offline verification')}</h1>
    <p>{t('文件仅在本机读取。包含证明和完整历史对应同一规模的检查点，一致性证明对应起始检查点。',
'Files stay on this device. Match inclusion or history to the same size, and consistency to the starting checkpoint.')}</p>
    <form onChange={()=>set(undefined)} onSubmit={async e=>{
      e.preventDefault()
      if (!proof || !prior) return
      set(undefined)
      setBusy(true)
      try {
        const data=JSON.parse(await proof.text())
        const cp=await savedAnchor(JSON.parse(await prior.text()))
        if (data?.kind==='inclusion' || data?.kind==='consistency') {
          set((await verify(data,cp))!==null ? JSON.stringify(data,null,2):null)
        } else {
          set(await verifySnapshot(data,cp)?JSON.stringify(cp,null,2):null)
        }
      } catch { set(null) }
      finally { setBusy(false) }
    }}>
      <label>{t('待核对的证明或完整历史','Proof or full history to check')}
        <input type="file" disabled={busy} accept=".json" required onChange={e=>setProof(e.target.files?.[0])}/>
      </label>
      <label>{t('先前独立保存的检查点或完整历史','Previously saved checkpoint or full history')}
        <input type="file" disabled={busy} accept=".json" required onChange={e=>setPrior(e.target.files?.[0])}/>
      </label>
      <button className="action" disabled={busy || !proof || !prior}><FileCheck2/>{t('本地验证','Verify locally')}</button>
    </form>
    {busy && <Status/>}
    {result!==undefined && <Status valid={result!==null} pinned/>}
    {result && <pre>{result}</pre>}
  </section>
}

function Anchors({current,data,pending}:{current:Checkpoint,data?:Anchor|null,pending:ReactNode}) {
  return <section className="timestamp">
    <strong>OpenTimestamps</strong>
    {data===undefined ? pending : data===null ? <span>{t('暂无时间戳','No timestamp yet')}</span> : <>
      <code title={data.root}>#{data.size} · {cut(data.root)}</code>
      <span>{data.status==='pending'?t('日历已收件，Bitcoin 尚未确认','Calendar receipt available · Bitcoin unconfirmed'):
        t('已取得 Bitcoin 证明，需独立核验','Bitcoin proof available · verify independently')}</span>
      {(data.size>current.size || (data.size===current.size && data.root!==current.root)) &&
        <span className="error">{t('与当前检查点不匹配','Checkpoint mismatch')}</span>}
      <div className="actions">
        <a href={'/v1/anchors/'+data.size+'.txt'} download={'root-'+data.size+'.txt'}><Download/>{t('树根','Root')}.txt</a>
        <a href={'/v1/anchors/'+data.size+'.ots'} download={'root-'+data.size+'.txt.ots'}><Download/>.ots</a>
      </div>
    </>}
  </section>
}

function CheckpointNumber({size,connected}:{size:number,connected:boolean}) {
  const [initial]=useState(size)
  return <div className="metric"><Fingerprint/><div>
    <small>{t('检查点','Checkpoint')}{connected && <span className="live">{t('实时','Live')}</span>}</small>
    <strong key={size} className={size>initial?'updated':undefined}>#{size}</strong>
  </div></div>
}

function Online({anchor}:{anchor:string}) {
  const checkpoint=useRead<Checkpoint>('checkpoint')
  const receipt=useRead<Anchor|null>('anchors/latest')
  const [live,set]=useState<Partial<Frame>>({})
  const [connection,setConnection]=useState<'connecting'|'live'|'offline'>('connecting')
  useEffect(()=>subscribe(frame=>{
    set(last=>advance(last,frame))
    setConnection('live')
  },undefined,()=>setConnection('offline')),[])
  useEffect(()=>{
    set(last=>advance(last,{checkpoint:checkpoint.data,anchor:receipt.data}))
  },[checkpoint.data,receipt.data])
  const cp=live.checkpoint
  if (!cp) return checkpoint.pending
  return <>
    <div className="summary">
      <CheckpointNumber size={cp.size} connected={connection==='live'}/>
      <div className="metric">
        <div><small>{t('树根','Merkle root')}</small><code title={cp.root}>{cut(cp.root,12)}</code></div>
        <CopyText value={cp.root} label={t('复制树根','Copy root')}/>
      </div>
      <div className="actions">
        <DownloadFile value={cp} name={'checkpoint-'+cp.size+'.json'}>{t('检查点','Checkpoint')}</DownloadFile>
        <DownloadHistory cp={cp}/>
        <button title={t('刷新','Refresh')} onClick={()=>{checkpoint.reload();receipt.reload()}}><RefreshCw/></button>
      </div>
    </div>
    {connection==='offline' && <small role="status">{t('实时连接已断开，正在重连…','Live updates disconnected. Reconnecting…')}</small>}
    <Anchors current={cp} data={live.anchor} pending={receipt.pending}/>
    {anchor==='#compare' ? <HistoryView current={cp}/> : <Records latest={cp} anchor={anchor}/>}
  </>
}

function App() {
  const [anchor,route] = useState(location.hash)
  const mode = anchor==='#compare'?'compare':anchor==='#verify'?'verify':'records'
  useEffect(()=>{
    const sync = ()=>{route(location.hash);window.scrollTo(0,0)}
    window.addEventListener('hashchange',sync)
    return ()=>window.removeEventListener('hashchange',sync)
  },[])
  return <>
    <header><div className="bar">
      <a className="logo" href="#records"><ListTree/>Lean4Human <span>{t('公开日志','Transparency')}</span></a>
      <nav>
        <a href="#records" aria-current={mode==='records'}><History/>{t('事件','Records')}</a>
        <a href="#compare" aria-current={mode==='compare'}><GitCompareArrows/>{t('检查点','Compare')}</a>
        <a href="#verify" aria-current={mode==='verify'}><FileCheck2/>{t('本地验证','Verify file')}</a>
      </nav>
      <button className="language" onClick={()=>{try {localStorage.setItem('language',t('en','zh'));location.reload()} catch {alert(t('无法保存语言偏好','Unable to save language preference'))}}}><Globe/>{t('English','中文')}</button>
    </div></header>
    <main>
      {mode==='verify'? <Local/> : <Online anchor={anchor}/>}
    </main>
  </>
}

createRoot(document.getElementById('root')!).render(<App/>)

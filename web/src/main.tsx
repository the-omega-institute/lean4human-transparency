import {useState, useEffect, type ReactNode} from 'react'
import {createRoot} from 'react-dom/client'
import {ArrowLeft, ArrowRight, Check, CircleAlert, Copy, Download, FileCheck2,
  GitCompareArrows, Globe, History, KeyRound, Link2, ListTree, RefreshCw, Search, ShieldCheck,
  Upload, X, Fingerprint, FileJson, ChevronRight, Network} from 'lucide-react'
import {check, type Proof, type Checkpoint, type Result} from './verify.ts'
import '@fontsource-variable/geist'
import './style.css'

const zh = (localStorage.getItem('language') || navigator.language).startsWith('zh')
const t = (cn:string,en:string) => zh ? cn : en
document.documentElement.lang = t('zh-CN','en')
document.title = t('Lean4Human 公开日志','Lean4Human Transparency')
const cut = (s:string, size=8) => s.length <= size*2 ? s : s.slice(0,size)+'…'+s.slice(-size)
const utc = (s:string) => s.replace('T',' ').slice(0,19)
type Inclusion = Extract<Proof,{kind:'inclusion'}>
type Page = {entries:{index:number,entry:string}[],nextBefore:number|null}

async function request<T>(path:string,signal:AbortSignal):Promise<T> {
  const response = await fetch('/v1/'+path,{signal})
  if (!response.ok) throw Error('HTTP '+response.status)
  return await response.json()
}

function useRead<T>(path:string|null) {
  const [loaded,set] = useState<{path:string, data?:T, error?:boolean}>()
  const [revision,retry] = useState(0)
  useEffect(()=>{
    if (!path) return
    const ctrl = new AbortController()
    set({path})
    request<T>(path,ctrl.signal).then(data=>set({path,data})).catch(()=>{
      if (!ctrl.signal.aborted) set({path,error:true})
    })
    return ()=>ctrl.abort()
  },[path,revision])
  const data = path === loaded?.path ? loaded.data : undefined
  const pending = path === loaded?.path && loaded.error
    ? <button className="error" onClick={()=>retry(revision+1)}><RefreshCw/>{t('读取失败，重试','Unavailable. Retry')}</button>
    : <span role="status">{t('读取中…','Loading…')}</span>
  return {data,pending,reload:()=>retry(revision+1)}
}

function CopyText({value,label=t('复制','Copy'),icon=<Copy/>}:{value:string,label?:string,icon?:ReactNode}) {
  const [state,set] = useState('')
  const feedback = state==='ok'? t('已复制','Copied') : state==='fail'? t('复制失败','Copy failed') : label
  return <button title={feedback} aria-label={feedback} onClick={async ()=>{
    try { await navigator.clipboard.writeText(value); set('ok') } catch { set('fail') }
    setTimeout(()=>set(''),1800)
  }}>{state==='ok'? <Check/> :state==='fail'?<CircleAlert/>:icon}</button>
}

function DownloadFile({value,name,children}:{value:unknown,name:string,children?:ReactNode}) {
  const title = t('下载','Download')+' '+name
  return <button title={title} aria-label={title} onClick={()=>{
    const bytes = typeof value==='string' ? value : JSON.stringify(value)
    const link = document.createElement('a')
    link.href = URL.createObjectURL(new Blob([bytes],{type:'application/json'}))
    link.download = name
    link.click()
    setTimeout(()=>URL.revokeObjectURL(link.href),1000)
  }}><Download/>{children}</button>
}

function Datum({name,value}:{name:string,value:string}) {
  return <div className="datum"><dt>{name}</dt><dd><code>{value}</code><CopyText value={value}/></dd></div>
}

function Status({result,pinned=false}:{result?:Result,pinned?:boolean}) {
  if (!result) return <p role="status">{t('本地计算中…','Verifying locally…')}</p>
  const failures = {
    unsupported:t('浏览器不支持 Ed25519，请使用离线工具。','Ed25519 unavailable. Use the offline verifier.'),
    previous:t('与保存的检查点不一致。','Saved checkpoint mismatch.'),
    signature:t('签名与公钥不匹配。','Signature does not match the key.'),
    invalid:t('数据、密钥或证明路径无效。','Invalid data, key or proof path.')
  }
  return <div role="status" className={'outcome '+(result.valid?'pass':'fail')}>
    {result.valid?<ShieldCheck/>:<CircleAlert/>}
    <span>{result.valid?t('签名与证明有效','Signature and proof valid'):failures[result.error || 'invalid']}
    {result.valid && <small>{pinned?t('使用输入的公钥核验','Checked against supplied key'):t('使用站点公钥，身份未独立确认','Site key · identity not independently confirmed')}</small>}</span>
  </div>
}

function HistoryView({size,siteKey}:{size:number,siteKey:string}) {
  const [a,setA] = useState(String(Math.max(0,size-1)))
  const [b,setB] = useState(String(size))
  const valid = [a,b].every(s=>/^(0|[1-9]\d*)$/.test(s)) && +a<=+b && +b<=size
  const [pair,setPair] = useState('')
  const proof = useRead<Proof>(pair?'consistency/'+pair:null)
  const [result,setResult] = useState<Result>()
  useEffect(()=>{
    let active = true
    const p = proof.data
    if (p?.kind === 'consistency' && p.previous.size+'/'+p.checkpoint.size === pair) {
      check(p,siteKey).then(r=>{if(active)setResult(r)})
    } else if (p) setResult({valid:false,steps:[]})
    return ()=>{active=false}
  },[pair,proof.data,siteKey])
  return <section className="tool">
    <h1>{t('比较检查点','Compare checkpoints')}</h1>
    <form onSubmit={e=>{e.preventDefault();if(valid)setPair(a+'/'+b)}}>
      <div className="fields">{[a,b].map((v,i)=><label key={i}>
        {i?t('结束规模','End size'):t('起始规模','Start size')}
        <input type="number" min="0" max={size} required value={v} onChange={e=>{
          (i?setB:setA)(e.target.value);setPair('');setResult(undefined)
        }}/>
      </label>)}</div>
      <button className="action" disabled={!valid}><GitCompareArrows/>{t('检查一致性','Check consistency')}</button>
      {!valid && <span className="error">{t('请输入递增的规模，最大为 ','Enter ordered sizes up to ')}{size}</span>}
    </form>
    {pair && (!proof.data ? proof.pending : <>
      <Status result={result}/>
      {proof.data.kind==='consistency' && [proof.data.previous,proof.data.checkpoint].map((cp,i)=>
        <div className="line" key={i}><strong>#{cp.size}</strong><code>{cp.root}</code><DownloadFile value={cp} name={'checkpoint-'+cp.size+'.json'}/></div>)}
      <div className="line"><span>{t('新增条目','New records')}　{+b-+a}</span>
      <DownloadFile value={proof.data} name={'consistency-'+a+'-'+b+'.json'}>{t('一致性证明','Consistency proof')}</DownloadFile></div>
    </>)}
  </section>
}

function Trail({result}:{result:Result}) {
  const [focus,select] = useState(0)
  const steps = result.steps
  const step = steps[focus]
  if (!result.valid || !step) return null
  return <div className="trail">
    <div className="line"><b>{t('验证路径','Merkle path')}</b>
      <span>{focus} / {steps.length-1}</span></div>
    <div className="rungs">{steps.map(({side},i)=><button key={i}
      title={i===0?t('叶子','Leaf'):t('第 ','Step ')+i}
      aria-pressed={focus===i} onClick={()=>select(i)}>
      <svg viewBox="0 0 38 68" aria-hidden="true">
        <path d={i===0?'M19 34H38':i===steps.length-1?'M0 34H19':'M0 34H38'}/>
        {side && <><path className="fork" d={'M19 34L5 '+(side==='left'?10:58)}/>
        <circle className="sibling" cx={5} cy={side==='left'?10:58} r={4}/></>}
        <circle cx={19} cy={34} r={focus===i?8:5}/>
      </svg>
    </button>)}</div>
    <div className="line ends"><span>{t('叶子','Leaf')}</span><span>{t('树根','Root')}</span></div>
    <dl><Datum name={!focus?t('叶子哈希','Leaf hash'):t('节点哈希','Node hash')} value={step.hash}/>
      {step.sibling && <Datum name={step.side==='left'?t('左侧兄弟节点','Left sibling'):t('右侧兄弟节点','Right sibling')} value={step.sibling}/>}
    </dl>
  </div>
}

function parse(raw:string) {
  const value = JSON.parse(raw)
  return {id:String(value.id), at:utc(value.recordedAt), data:value.data}
}
function eventTitle(entry:ReturnType<typeof parse>) {
  return typeof entry.data?.problemId==='string' ? entry.data.problemId : entry.id
}

function Detail({index,size,siteKey,expected,close}:{index:number,size:number,siteKey:string,expected?:string,close:()=>void}) {
  const {data,pending} = useRead<Inclusion>('inclusion/'+index+'/'+size)
  const [result,set] = useState<Result>()
  const [raw,showRaw] = useState(false)
  useEffect(()=>{
    if (!data) return
    let active=true
    if (data.kind==='inclusion' && data.index===index && data.checkpoint.size===size
      && (expected===undefined || expected===data.entry)) {
      check(data,siteKey).then(r=>{if(active)set(r)})
    } else set({valid:false,steps:[]})
    return ()=>{active=false}
  },[data,index,size,siteKey,expected])
  const link = location.origin+'/explorer/#record/'+index+'/'+size
  return <section className="details">
    <div className="line"><h2>{t('记录','Record')} #{index}</h2>
      <div className="actions">
        <CopyText value={link} label={t('复制固定链接','Copy permanent link')} icon={<Link2/>}/>
        {data && <DownloadFile name={'inclusion-'+index+'-'+size+'.json'} value={data}>{t('证明','Proof')}</DownloadFile>}
        <button className="mobile" title={t('返回列表','Back to list')} onClick={close}><X/></button>
      </div></div>
    {!data ? pending : <>
      <Status result={result}/>
      <div className="line"><div className="segments">
        <button aria-pressed={!raw} onClick={()=>showRaw(false)}><Network/>{t('包含证明','Inclusion')}</button>
        <button aria-pressed={raw} onClick={()=>showRaw(true)}><FileJson/>{t('原始数据','Raw JSON')}</button></div>
        <code>#{size}</code></div>
      {raw?<><pre>{data.entry}</pre><DownloadFile name={'entry-'+index+'.json'} value={data.entry}>{t('下载原文','Download original')}</DownloadFile></>:
      <>{result && <Trail result={result}/>}
      <dl><Datum name={t('检查点树根','Checkpoint root')} value={data.checkpoint.root}/>
        <Datum name={t('签名','Signature')} value={data.checkpoint.signature}/></dl></>}
    </>}
  </section>
}

function Records({latest,siteKey,anchor}:{latest:Checkpoint,siteKey:string,anchor:string}) {
  const [text,edit] = useState('')
  const [q,search] = useState('')
  const [pages,setPages] = useState<number[]>([latest.size])
  const cursor = pages.at(-1)!
  const {data,pending} = useRead<Page>('entries?limit=20&before='+cursor+'&q='+encodeURIComponent(q))
  const pinned = /^#record\/(\d+)\/(\d+)$/.exec(anchor)
  const index = pinned ? Number(pinned[1]) : data?.entries[0]?.index
  const size = pinned ? Number(pinned[2]) : latest.size
  const selected = data?.entries.find(row=>row.index===index)
  const reset = () => {location.hash='records'}
  return <div className={'records '+(pinned?'open':'')}>
    <section className="listing">
      <form className="search" onSubmit={e=>{e.preventDefault();search(text.trim());setPages([latest.size]);reset()}}>
        <Search/><input value={text} maxLength={256} type="search" placeholder={t('题号、提交 SHA 或来源','Problem, commit SHA or source')}
         aria-label={t('搜索记录','Search records')} onChange={e=>edit(e.target.value)}/>
        {(text || q) && <button type="button" title={t('清除','Clear')} onClick={()=>{edit('');search('');setPages([latest.size]);reset()}}><X/></button>}
        <button type="submit" className="action">{t('搜索','Search')}</button>
      </form>
      <div className="line tablehead"><h2>{q?t('搜索结果','Results'):t('事件记录','Records')}</h2>
        <div className="actions"><button title={t('上一页','Previous page')} disabled={pages.length<2}
          onClick={()=>{setPages(pages.slice(0,-1));reset()}}><ArrowLeft/></button>
          {pages.length}
          <button title={t('下一页','Next page')} disabled={!data?.nextBefore}
            onClick={()=>{if(data?.nextBefore)setPages([...pages,data.nextBefore]);reset()}}><ArrowRight/></button></div>
      </div>
      {!data ? pending : !data.entries.length?<p>{q?t('无匹配记录','No matching records'):t('尚未收录事件','No entries yet')}</p>:
        <div className="rows">{data.entries.map(row=>{
          const event = parse(row.entry)
          return <a className="record" aria-current={row.index===index} key={row.index}
             href={'#record/'+row.index+'/'+latest.size}>
            <code>#{row.index}</code>
            <span className="subject"><b title={eventTitle(event)}>{eventTitle(event)}</b>
              <small>{event.id.split(':')[0]}<time>{event.at} UTC</time></small></span>
            <span className="verdict">{event.data?.verdict==='proved'?t('已证明','Proved'):event.data?.verdict==='disproved'?t('已否证','Disproved'):t('事件','Event')}</span>
            <ChevronRight/>
          </a>
        })}</div>}
    </section>
    {index!==undefined && <Detail key={index+'/'+size+'/'+siteKey} index={index} size={size} siteKey={siteKey} expected={selected?.entry} close={reset}/>}
  </div>
}

function Local() {
  const [key,setKey] = useState('')
  const [proof,setProof] = useState<File>()
  const [prev,setPrev] = useState<File>()
  const [result,setResult] = useState<Result>()
  const [checked,setChecked] = useState<Proof>()
  const [busy,setBusy] = useState(false)
  const [missing,setMissing] = useState(false)
  const reset = ()=>{setResult(undefined);setChecked(undefined);setMissing(false)}
  return <section className="tool"><h1>{t('离线核验','Offline verification')}</h1>
    <p>{t('文件仅在本机读取。公钥需要从可信渠道单独取得。','Files stay on this device. Obtain the key from an independent source.')}</p>


    <form onChange={reset} onSubmit={async e=>{
      e.preventDefault()
      if (!proof) return
      reset();setBusy(true)
      try {
        const data:Proof = JSON.parse(await proof.text())
        if (data.kind==='consistency' && !prev) {setMissing(true);return}
        const prior = data.kind==='consistency' ? JSON.parse(await prev!.text()) : undefined
        if (data.kind==='consistency' && !prior) throw Error()
        const outcome = await check(data,key,prior)
        setResult(outcome)
        if(outcome.valid) setChecked(data)
      } catch { setResult({valid:false,steps:[]}) }
      finally {setBusy(false)}
    }}>
      <label>{t('独立保存的公钥','Saved public key')} (Base64 SPKI)
        <input value={key} onChange={e=>setKey(e.target.value)} disabled={busy} required spellCheck={false}/>
      </label>
      <label>{t('证明文件','Proof file')}
        <input type="file" disabled={busy} accept=".json" required onChange={e=>setProof(e.target.files?.[0])}/>
      </label>
      <label>{t('起始检查点（一致性证明必填）','Saved starting checkpoint (required for consistency)')}
        <input type="file" disabled={busy} accept=".json" onChange={e=>setPrev(e.target.files?.[0])}/>
      </label>
      <button className="action" disabled={busy || !proof || !key.trim()}><Upload/>{t('本地验证','Verify locally')}</button>
      {missing && <p className="error">{t('请选择原先保存的检查点。','Select the saved checkpoint.')}</p>}
    </form>
    {result && <Status result={result} pinned/>}
    {checked && <><Datum name={t('检查点','Checkpoint')+' #'+checked.checkpoint.size} value={checked.checkpoint.root}/>
      {checked.kind==='inclusion'&& <><strong>#{checked.index}</strong><pre>{checked.entry}</pre></>}
      {checked.kind==='consistency'&&<Datum name={t('起始检查点','Starting checkpoint')+' #'+checked.previous.size} value={checked.previous.root}/>}</>}
  </section>
}

function App() {
  const [anchor,route] = useState(location.hash)
  const mode = anchor==='#compare'?'compare':anchor==='#verify'?'verify':'records'
  const checkpoint = useRead<Checkpoint>(mode==='verify'?null:'checkpoint')
  const key = useRead<{publicKey:string}>(mode==='verify'?null:'key')
  const cp = checkpoint.data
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
      <button className="language" onClick={()=>{localStorage.setItem('language',t('en','zh'));location.reload()}}><Globe/>{t('English','中文')}</button>
    </div></header>
    <main>
      {mode==='verify'? <Local/> : !cp? checkpoint.pending : !key.data? key.pending : <>
        <div className="summary">
          <div className="metric"><Fingerprint/><div><small>{t('检查点','Checkpoint')}</small><strong>#{cp.size}</strong></div></div>
          <div className="metric">
            <div><small>{t('树根','Merkle root')}</small><code title={cp.root}>{cut(cp.root,12)}</code></div>
            <CopyText value={cp.root} label={t('复制树根','Copy root')}/>
          </div>
          <div className="metric">
            <div><small>Ed25519</small><code title={key.data.publicKey}>{cut(key.data.publicKey,8)}</code></div>
            <CopyText value={key.data.publicKey} icon={<KeyRound/>} label={t('复制公钥','Copy public key')}/>
          </div>
          <div className="actions">
            <DownloadFile value={cp} name={'checkpoint-'+cp.size+'.json'}>{t('检查点','Checkpoint')}</DownloadFile>
            <button title={t('刷新','Refresh')} onClick={()=>{checkpoint.reload();key.reload()}}><RefreshCw/></button>
          </div>
        </div>
        {mode==='records' ? <Records key={cp.signature} latest={cp} siteKey={key.data.publicKey} anchor={anchor}/> :
         <HistoryView key={cp.signature} size={cp.size} siteKey={key.data.publicKey}/>}
      </>}
    </main>
  </>
}

createRoot(document.getElementById('root')!).render(<App/>)

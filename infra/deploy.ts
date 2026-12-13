import {deepStrictEqual} from 'node:assert'
import {readFileSync,writeFileSync} from 'node:fs'
import {setTimeout as delay} from 'node:timers/promises'

export function target(branch:string, project:string, app:string, org:string) {
  if (!['main','dev'].includes(branch) || !/^[a-z][a-z0-9-]+$/.test(project)
      || !/^[a-z][a-z0-9-]+$/.test(app) || !/^[0-9a-f-]{36}$/.test(org)) throw Error('invalid release target')
  return {branch,project,app,org,source:branch === 'dev'
    ? 'https://lean4human-lean4human-staging.apps.nyxid.ai' : 'https://lean4human.org'}
}
type Target = ReturnType<typeof target>
export function manifest(t:Target,digest:string) {
  if (!/^sha256:[0-9a-f]{64}$/.test(digest)) throw Error('immutable image required')
  return {target_org_id:t.org, services:{[t.app]:{
    image:'ghcr.io/the-omega-institute/lean4human-transparency-app@'+digest,
    port:8080,health_path:'/healthz',replicas:1,env:{SOURCE_URL:t.source},routes:['/'],expose:'public',
    volumes:[{name:'history',mount_path:'/data',type:'pvc',size:'1Gi'}],
    resources:{cpu_request:'100m',memory_request:'128Mi',cpu_limit:'500m',memory_limit:'512Mi'}
  }}}
}

export function plan(t:Target,digest:string,current:any) {
  const body = manifest(t,digest)
  if (!current) {
    if (t.branch !== 'main') throw Error('existing staging volume required')
    return {body,generation:0,write:true}
  }
  if (current.name !== t.app || current.project !== t.project || current.owner !== t.org
    || !Number.isSafeInteger(current.generation) || current.generation < 1) throw Error('unexpected app')
  const live = structuredClone(current.spec)
  const svc = live.services[t.app]
  const write = svc.image !== body.services[t.app].image
  delete svc.image_digest
  svc.image = body.services[t.app].image
  deepStrictEqual(live,{services:body.services},'unexpected service configuration, preserve the volume')
  return {body,generation:current.generation,write}
}

export function check(t:Target,digest:string,status:any) {
  const service = status.services[t.app]
  const pods = service.pods.filter((p:any)=>p.ready)
  if (status.phase !== 'ready' || status.route.serving !== true || service.ready !== 1
      || pods.length !== 1 || pods[0].app_container.image_id !== manifest(t,digest).services[t.app].image)
    throw Error('rollout does not serve the requested image')
}

export function scope(t:Target,services:any[]) {
  if (services.length !== 1 || services[0].service_slug !== 'chrono-cd') throw Error('unexpected service')
  const exact = (value:unknown)=>({type:'exact',value})
  const closed = (properties:object)=>({type:'object',properties,required:Object.keys(properties).sort()})
  const spec = manifest(t,'sha256:'+'0'.repeat(64))
  const fields = Object.fromEntries(Object.entries(spec.services[t.app]).map(([k,v])=>[k,exact(v)]))
  const body = closed({target_org_id:exact(t.org),services:closed({
    [t.app]:closed({...fields,image:{type:'string',max_length:512}})
  })})
  const rules:Record<string,any> = {}
  for (const [method,suffix] of [['GET',''],['PUT',''],['GET','/status']]) {
    const ops = services[0].operations.filter((op:any)=>op.method===method
      && op.path==='/api/v1/projects/{project}/apps/{app}'+suffix)
    if (ops.length!==1 || !ops[0].endpoint_id || ops[0].endpoint_id in rules) throw Error('unknown operation')
    rules[ops[0].endpoint_id] = {
      path:{project:exact(t.project),app:exact(t.app)}, query:{org_id:{required:true,rule:exact(t.org)}},
      ...(method==='PUT'?{body}:{})
    }
  }
  return rules
}

if (import.meta.main) {
  const e = process.env
  const t = target(e.GITHUB_REF_NAME!,e.CD_PROJECT!,e.CD_APP!,e.CD_ORG!)
  if (process.argv[2] === 'scope') {
    console.log(JSON.stringify(scope(t,JSON.parse(readFileSync(0,'utf8')))))
  } else {
    const digest = e.DIGEST!
    const get = async (suffix:string,write?:ReturnType<typeof plan>)=>{
      const url = 'https://api.nyxid.ai/api/v1/proxy/s/chrono-cd/api/v1/projects/'+t.project+'/apps/'+t.app+suffix+'?org_id='+t.org
      const response = await fetch(url,{method:write?'PUT':'GET',signal:AbortSignal.timeout(60000),
        redirect:'error',headers:{'X-API-Key':e.CHRONO_CD_API_KEY!,Accept:'application/json',
          ...(write?{'Content-Type':'application/json','If-Match':String(write.generation)}:{})},
        body:write?JSON.stringify(write.body):undefined})
      if (!write && !suffix && response.status===404) return null
      if (!response.ok) throw Error('chrono-cd returned HTTP '+response.status)
      return response.json()
    }
    const current = await get('')
    const change = plan(t,digest,current)
    const accepted = change.write ? await get('',change) : current
    if (plan(t,digest,accepted).write || accepted.generation !== change.generation+Number(change.write))
      throw Error('unexpected generation')
    console.log('Accepted generation',accepted.generation,accepted.url)
    // A single delayed verification follows the template rollout contract.
    if (change.write) await delay(8*60*1000)
    check(t,digest,await get('/status'))
    const final = await get('')
    if (plan(t,digest,final).write || final.generation!==accepted.generation) throw Error('superseded')
    const res = await fetch(new URL('/explorer/',final.url), {signal:AbortSignal.timeout(30000)})
    if (!res.ok || !(await res.text()).includes('id="root"')) throw Error('missing explorer')
    writeFileSync('verified.json',JSON.stringify({sha:e.GITHUB_SHA,tree:e.TREE,run:e.GITHUB_RUN_ID,
      attempt:e.GITHUB_RUN_ATTEMPT,origin:final.url,generation:final.generation,digest}))
  }
}

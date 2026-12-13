import {test} from 'node:test'
import assert from 'node:assert/strict'
import {target, manifest, scope, plan, check} from './deploy.ts'

const t = target('dev','apps','lean4human-log','00000000-1111-4222-8333-444444444444')
const digest = 'sha256:' + 'b'.repeat(64)
const spec = manifest(t,digest)
const app = {owner:t.org,project:t.project,name:t.app,spec:{services:spec.services},generation:3}
const paths = ['GET','PUT','GET'].map((method,i)=>({endpoint_id:String(i),method,
  path:'/api/v1/projects/{project}/apps/{app}'+(i === 2 ? '/status':'')}))

test('production and staging use independent targets and immutable images',()=>{
  assert.throws(()=>target('topic','apps',t.app,t.org))
  assert.throws(()=>manifest(t,'latest'))
  assert.notEqual(t.source,target('main','apps',t.app,t.org).source)
  assert.throws(()=>plan(t,digest,null))
  assert.throws(()=>plan(t,digest,{...app,owner:'other'}))
  assert.throws(()=>plan(t,digest,{...app,spec:{services:{}}}))
  assert.equal(plan(t,digest,app).write,false)
  assert.equal(plan(t,'sha256:'+'d'.repeat(64),app).write,true)
})

test('scope is confined to one app, org and a closed single service spec',()=>{
  const service = {service_slug:'chrono-cd',operations:paths}
  const rules = scope(t,[service])
  assert.deepEqual(Object.keys(rules),['0','1','2'])
  assert.equal(rules['1'].path.app.value,t.app)
  assert.equal(rules['1'].query.org_id.rule.value,t.org)
  assert.equal(rules['1'].body.properties.services.properties[t.app].properties.volumes.value[0].name,'history')
  assert.throws(()=>scope(t,[{...service,operations:[...paths,paths[0]]}]))
})

test('rollout requires the actual image and a serving route',()=>{
  const status = {phase:'ready',route:{serving:true},services:{[t.app]:{ready:1,pods:[
    {ready:true,app_container:{image_id:spec.services[t.app].image}}]}}}
  assert.doesNotThrow(()=>check(t,digest,status))
  assert.throws(()=>check(t,digest,{...status,route:{serving:false}}))
  assert.throws(()=>check(t,'sha256:'+'e'.repeat(64),status))
})

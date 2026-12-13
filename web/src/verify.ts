export type Checkpoint = {size:number, root:string, signature:string}
export type Proof = {checkpoint:Checkpoint, path:string[]} & (
  {kind:'inclusion', index:number, entry:string} |
  {kind:'consistency', previous:Checkpoint}
)
type Step = {hash:string, side?:'left'|'right', sibling?:string}
export type Result = {valid:boolean, steps: Step[], error?:'unsupported'|'signature'|'previous'|'invalid'}

const text = new TextEncoder()
const validNumber = (n:number) => Number.isSafeInteger(n) && n >= 0
const hash = (value:string) => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value)
const decode = (hex:string) => Uint8Array.from(hex.match(/../g)!, v => parseInt(v,16))

function bytes(data:string) {
  const raw = atob(data)
  if (btoa(raw) !== data) throw Error('Invalid Base64')
  return Uint8Array.from(raw,c => c.charCodeAt(0))
}
async function digest(...parts:Uint8Array[]) {
  const data = new Uint8Array(parts.reduce((n,part) => n+part.length,0))
  let offset = 0
  for (const part of parts) {
    data.set(part,offset)
    offset += part.length
  }
  const result = await crypto.subtle.digest('SHA-256',data)
  return Array.from(new Uint8Array(result),v => v.toString(16).padStart(2,'0')).join('')
}
const branch = (left:string,right:string) => digest(Uint8Array.of(1),decode(left),decode(right))

async function signed(c:Checkpoint,key:CryptoKey) {
  if (!validNumber(c.size) || !hash(c.root) || typeof c.signature !== 'string') return false
  if (!c.size && c.root !== await digest()) return false
  const message = text.encode('transparency/v1\n'+c.size+'\n'+c.root+'\n')
  return crypto.subtle.verify('Ed25519',key,bytes(c.signature),message)
}

export function same(a:Checkpoint,b:Checkpoint) {
  return a.size === b.size && a.root === b.root && a.signature === b.signature
}

// RFC 9162 §2.1.3 and §2.1.4, using the unmodified entry bytes in the downloaded proof.
export async function check(input:unknown,publicKey:string,saved?:Checkpoint):Promise<Result> {
  const steps:Step[] = []
  const fail = (error:Result['error']='invalid'):Result => ({valid:false,steps,error})
  if (!globalThis.crypto?.subtle) return fail('unsupported')
  try {
    const proof = input as Proof
    const {checkpoint:c, path} = proof
    if (!Array.isArray(path) || path.length > 54 || !path.every(hash)) return fail()
    const key = await crypto.subtle.importKey('spki',bytes(publicKey.trim()),'Ed25519',false,['verify'])
    if (!await signed(c,key)) return fail('signature')
    let index:number, current:string, prefix:string|undefined
    let last = c.size - 1, start = 0
    if (proof.kind === 'inclusion') {
      if (!validNumber(proof.index) || proof.index > last || typeof proof.entry !== 'string') return fail()
      index = proof.index
      current = await digest(Uint8Array.of(0),text.encode(proof.entry))
    } else if (proof.kind === 'consistency') {
      const prev = proof.previous
      if (!await signed(prev,key)) return fail('signature')
      if (saved && !same(saved,prev)) return fail('previous')
      if (prev.size > c.size) return fail()
      if (prev.size === 0 || prev.size === c.size) {
        return !path.length && (prev.size === 0 || same(c,prev)) ? {valid:true,steps} : fail()
      }
      index = prev.size-1
      while (index%2 === 1) {
        index = Math.floor(index/2)
        last = Math.floor(last/2)
      }
      current = index === 0 ? prev.root : path[start++]
      if (!current) return fail()
      prefix = current
    } else return fail()
    steps.push({hash:current})
    for (const sibling of path.slice(start)) {
      if (!last) return fail()
      const left = index%2 === 1 || index === last
      if (left) {
        current = await branch(sibling,current)
        if (prefix) prefix = await branch(sibling,prefix)
        while (index && index%2 === 0) {
          index /= 2
          last = Math.floor(last/2)
        }
      } else current = await branch(current,sibling)
      steps.push({hash:current, side:left?'left':'right',sibling})
      index = Math.floor(index/2)
      last = Math.floor(last/2)
    }
    if (last || current !== c.root || (proof.kind === 'consistency' && prefix !== proof.previous.root)) return fail()
    return {valid:true,steps}
  } catch (error) {
    return fail(error instanceof DOMException && error.name === 'NotSupportedError' ? 'unsupported' : 'invalid')
  }
}

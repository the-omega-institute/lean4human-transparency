import {createServer} from 'node:http'
import {once} from 'node:events'
import {readFile} from 'node:fs/promises'
import {extname} from 'node:path'
import {Ledger} from './ledger.ts'

function search(log:Ledger, query:string): [number,unknown] {
  const params = new URLSearchParams(query)
  for (const name of params.keys()) {
    if (!['before','limit','q'].includes(name) || params.getAll(name).length > 1) {
      return [400,{error:'unknown or repeated parameter'}]
    }
  }
  const before = params.get('before') ?? String(log.checkpoint().size)
  const limit = params.get('limit') ?? '20'
  const text = params.get('q') ?? ''
  if (!/^(0|[1-9]\d{0,15})$/.test(before) || !Number.isSafeInteger(Number(before))
      || !/^(100|[1-9]\d?)$/.test(limit) || text.length > 256 || text.includes('\0')) {
    return [400,{error:'invalid before, limit or search text'}]
  }
  return [200,log.entries(Number(before),Number(limit),text)]
}

// Never resolve arbitrary request paths against the project or the data volume.
export function webFile(url:string, accept:string):string|undefined {
  const path = url.split('?',1)[0]
  const html = accept.split(',').some(type => {
    const [mime,...parameters] = type.toLowerCase().split(';')
    return mime.trim() === 'text/html' && !parameters.some(p => /^q\s*=\s*0(?:\.0*)?$/.test(p.trim()))
  })
  if ((html && path === '/') || path === '/explorer/' || path === '/explorer') return 'index.html'
  if (/^\/assets\/[\w-][\w.-]*\.(js|css|woff2)$/.test(path)) return path.slice(1)
}

const types:Record<string,string> = {
  '.html':'text/html; charset=utf-8', '.js':'text/javascript; charset=utf-8',
  '.css':'text/css; charset=utf-8', '.woff2':'font/woff2',
}

export function read(log:Ledger, method:string, path:string): [number,unknown] {
  if (method !== 'GET') return [405,{error:'read only'}]
  if (path === '/healthz') return [200,{ready:true}]
  if (path === '/v1/key') return [200,{publicKey:log.publicKey}]
  if (path === '/' || path === '/v1/checkpoint') return [200,log.checkpoint()]
  if (path === '/v1/entries' || path.startsWith('/v1/entries?')) {
    return search(log,path.slice('/v1/entries'.length))
  }
  const match = /^\/v1\/(inclusion|consistency|checkpoint)\/(0|[1-9]\d{0,15})(?:\/(0|[1-9]\d{0,15}))?$/.exec(path)
  if (match) {
    const [,kind,a,b] = match
    const index = Number(a)
    const size = Number(b)
    const latest = log.checkpoint().size
    if (kind === 'checkpoint' && b === undefined && index <= latest) return [200,log.checkpoint(index)]
    if (size <= latest) {
      if (kind === 'inclusion' && index < size) return [200,log.inclusion(index,size)]
      if (kind === 'consistency' && index <= size) return [200,log.consistency(index,size)]
    }
  }
  return [404,{error:'unknown resource'}]
}

type Task = (log:Ledger,signal:AbortSignal) => Promise<void>

export async function serve(task?:Task) {
  const dir = process.env.LOG_DIR
  if (!dir) throw new Error('LOG_DIR required')
  const log = new Ledger(dir)
  const stop = new AbortController()
  const terminate = () => stop.abort()
  const server = createServer(async (req,res) => {
    try {
      const file = req.method === 'GET' && webFile(req.url ?? '',req.headers.accept ?? '')
      res.setHeader('Vary','Accept')
      res.setHeader('X-Content-Type-Options','nosniff')
      if (file) {
        const bytes = await readFile(new URL('../web/dist/'+file,import.meta.url))
        res.writeHead(200,{'Content-Type':types[extname(file)],
          'Cache-Control':file === 'index.html' ? 'no-cache' : 'public,max-age=31536000,immutable'})
        res.end(bytes)
        return
      }
      const [status,body] = read(log,req.method ?? '',req.url ?? '')
      res.writeHead(status,{'Content-Type':'application/json','Cache-Control':'no-store'})
      res.end(JSON.stringify(body))
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') {
        res.writeHead(404).end()
        return
      }
      console.error('log read failed',error)
      res.writeHead(500).end()
    }
  })
  try {
    server.listen(Number(process.env.PORT ?? 8080),'0.0.0.0')
    await once(server,'listening')
    process.once('SIGTERM',terminate)
    process.once('SIGINT',terminate)
    console.log(JSON.stringify({publicKey:log.publicKey,checkpoint:log.checkpoint()}))
    if (task) await task(log,stop.signal)
    else await once(stop.signal,'abort')
  } finally {
    process.off('SIGTERM',terminate)
    process.off('SIGINT',terminate)
    await new Promise<void>(done => server.close(() => done()))
    log.close()
  }
}

if (import.meta.main) await serve()

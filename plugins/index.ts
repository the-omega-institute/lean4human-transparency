import {collect} from './source.ts'

type Append = (id:string, data:unknown) => void
export type Plugin = {
  name:string
  collect:(origin:string, append:Append, signal:AbortSignal) => Promise<void>
}

// Each source owns its stable event ID namespace and public field selection.
export const plugins:readonly Plugin[] = [{name:'lean4human', collect}]

export async function scan(origin:string, append:Append, signal:AbortSignal, sources = plugins) {
  const failures:Error[] = []
  for (const source of sources) {
    signal.throwIfAborted()
    try {
      await source.collect(origin,(id,data) => {
        if (!id.startsWith(source.name+':')) throw Error('event ID outside plugin namespace')
        append(id,data)
      },signal)
    } catch (cause) {
      signal.throwIfAborted()
      failures.push(new Error(source.name + ' collection failed', {cause}))
    }
  }
  if (failures.length) throw new AggregateError(failures,'incomplete collection')
}

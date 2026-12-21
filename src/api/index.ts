import { invoke } from '@tauri-apps/api/core'
export interface Options {
  dir:string; format:'mp3'|'m4a'; rate:number; cover:boolean; number:boolean; skip:boolean; concurrency:number
}
export interface Track {bv:string;title:string;part:number;duration:number;cover:string;album:string;artist:string;index:number;related:string}
export interface Row {item:Track;done:boolean;busy:boolean;checked:boolean}
export interface Job {
  id:string;track:Track;status:string;progress:number;label:string;message:string;file:string;options:Options;created:number
  stage?:'preparing'|'connecting'|'downloading'|'downloaded'|'transcoding'|'saving'
  progressKnown?:boolean;elapsedSeconds?:number;downloadedBytes?:number;totalBytes?:number|null
}
export interface Catalog {id:string;rows:Row[];options:Options;warnings?:string[]}
export interface Snapshot {jobs:Job[];options:Options;logged:boolean;remember:boolean;active:number;canPause:boolean;canResume:boolean;failed:number;notice:string}
export async function api<T=void>(op:string, params:Record<string,unknown>={}):Promise<T>{
  const r=await invoke<{code:number;msg:string;data:T}>('call',{
    envelope:{requestId:crypto.randomUUID(),timestamp:Date.now(),request:{op,...params}}
  })
  if(r.code!==200)throw new Error(r.msg)
  return r.data
}

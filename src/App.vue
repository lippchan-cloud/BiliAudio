<script setup lang="ts">
import {ref,computed,onMounted,onUnmounted,watch} from 'vue'
import {ElMessage,ElMessageBox,ElCheckbox,ElDialog,ElSwitch,ElSelect,ElOption,ElInput} from 'element-plus'
import {AudioLines,Plus,ClipboardPaste,FolderOpen,Headphones,ArrowRight,ArrowUpRight,Download,Play,Pause,History,Settings2,Trash2,RotateCw,CircleHelp,ListMusic,Search,ChevronRight,UserRound,X,Check,FileAudio2,LoaderCircle,TriangleAlert,Link2,Layers3,ChevronDown,Music2,LogOut,SquareArrowOutUpRight} from 'lucide-vue-next'
import {api,type Profile,type Snapshot,type Job,type Catalog,type Options} from './api'
import Art from './Art.vue'
type Page='new'|'queue'|'history'|'settings'
const nav=[{id:'new',label:'提取音频',icon:Plus},{id:'queue',label:'下载队列',icon:ListMusic},{id:'history',label:'下载历史',icon:History}] as const
const page=ref<Page>('new'),text=ref(''),search=ref(''),range=ref(''),batch=ref(false),busy=ref(false),adding=ref(false)
const state=ref<Snapshot>(),opts=ref<Options>(),cat=ref<Catalog>(),checks=ref<boolean[]>([]),more=ref(false),auth=ref(false),waiting=ref(false),remember=ref(false),error=ref(''),warnings=ref<string[]>([])
// Only a parse for the current edit may install a catalog. Settings and
// periodic queue updates may refresh that catalog but never bring one back.
let editVersion=0
function clearResult(){
 cat.value=undefined
 checks.value=[]
 range.value=''
 warnings.value=[]
 error.value=''
}
watch([text,batch],()=>{editVersion++;clearResult()},{flush:'sync'})
const current=computed(()=>cat.value?.rows[0]?.item)
const indices=computed(()=>checks.value.flatMap((v,i)=>v?[i]:[]))
const estimate=computed(()=>{
 const rows=cat.value?.rows;if(!rows||!opts.value)return ''
 let time=0;for(const i of indices.value){const t=rows[i]?.item.duration;if(!t)return '';time+=t}
 return time>0?'约 '+(time*opts.value.rate/8000).toFixed(1)+' MB':''
})
const jobs=computed(()=>(state.value?.jobs||[]).filter(j=>(page.value==='history'?['done','missing'].includes(j.status):!['done','missing'].includes(j.status)) && (j.track.title+j.track.album+j.track.artist).toLowerCase().includes(search.value.toLowerCase())))
const filtering=computed(()=>search.value.length>0)
const clearOpen=ref(false),clearIds=ref<string[]>([]),cancelClear=ref<HTMLButtonElement>()
const pages=computed(()=>page.value==='settings'?'偏好设置':nav.find(v=>v.id===page.value)?.label)
function change(p:Page){page.value=p;search.value='';range.value=''}
function duration(n:number){return n?[...(n>=3600?[Math.floor(n/3600)]:[]),Math.floor(n%3600/60),n%60].map(k=>String(k).padStart(2,'0')).join(':'):'—'}
function sizeText(bytes:number){
 if(bytes<1000)return bytes+' B'
 if(bytes<1e6)return (bytes/1e3).toFixed(1)+' KB'
 if(bytes<1e9)return (bytes/1e6).toFixed(1)+' MB'
 return (bytes/1e9).toFixed(2)+' GB'
}
function statusText(job:Job){
 if(job.status!=='running')return job.label
 if(job.progressKnown){
  const percent=job.progress>0&&job.progress<1?'<1':Math.floor(job.progress)
  return job.label+' '+percent+'%'
 }
 if(job.elapsedSeconds&&['preparing','starting','resolving','connecting','cover'].includes(job.stage||''))return job.label+' · '+duration(job.elapsedSeconds)
 return job.label
}
function msg(e:unknown){return e instanceof Error?e.message:String(e)}
function fail(e:unknown){ElMessage.error(msg(e))}
async function safe(op:string,data={}){try{await api(op,data)}catch(e){fail(e)}}
const queue=computed(()=>state.value?.queue)
const profile=ref<Profile>(),loadingProfile=ref(false),profileError=ref(''),avatarError=ref(false)
const user=computed(()=>profile.value?.status==='verified'?profile.value:undefined)
const expired=computed(()=>profile.value?.status==='expired')
const accountLabel=computed(()=>{
 if(!state.value?.logged)return waiting.value?'等待登录确认':'登录 B 站'
 return user.value?.name||(expired.value?'登录已失效':loadingProfile.value?'正在验证账号':'登录待验证')
})
let profileRequest=0,profileAt=0
function clearProfile(){
 profileRequest++
 profile.value=undefined
 profileError.value=''
 avatarError.value=false
 loadingProfile.value=false
 profileAt=0
}
async function getProfile(){
 if(!state.value?.logged||loadingProfile.value)return
 const id=++profileRequest
 loadingProfile.value=true
 profileError.value=''
 try{
  const value=await api<Profile>('profile')
  if(id!==profileRequest)return
  profile.value=value
  avatarError.value=false
 }catch{
  if(id===profileRequest)profileError.value='暂时无法验证账号，登录信息仍保留在本机。'
 }finally{
  if(id===profileRequest){loadingProfile.value=false;profileAt=Date.now()}
 }
}
watch(()=>state.value?.logged,logged=>{
 clearProfile()
 if(logged)void getProfile()
})
function openAccount(){
 auth.value=true
 if(Date.now()-profileAt>60000)void getProfile()
}
let timer=0,loginTimer=0,fetching=false
const opening=ref(false),checking=ref(false),loginFeedback=ref('')
async function refresh(){
 if(fetching)return
 fetching=true
 try{
  const v=await api<Snapshot>('state')
  if(!opts.value)opts.value={...v.options}
  const changed=state.value&&state.value.jobs.map(j=>j.status).join()!==v.jobs.map(j=>j.status).join()
  state.value=v
  if(changed&&cat.value&&!busy.value&&!adding.value)sync(await api<Catalog>('catalog'),false)
 }catch(e){if(!state.value)error.value=msg(e)}
 finally{fetching=false}
}
function sync(c:Catalog,reset:boolean,fromParse=false){
 opts.value={...c.options}
 if(!c.id||(!fromParse&&c.id!==cat.value?.id))return
 const old=cat.value
 checks.value=c.rows.map((v,i)=>reset||old?.id!==c.id||old.rows[i]?.busy!==v.busy||old.rows[i]?.done!==v.done?v.checked:checks.value[i]&&!v.busy)
 cat.value=c
}
async function prefs(part:Partial<Options>){
 if(!opts.value)return
 const reset='skip' in part
 try{sync(await api<Catalog>('prefs',{options:{...opts.value,...part}}),reset)}catch(e){fail(e)}
}
async function choose(){try{sync(await api<Catalog>('choose'),true)}catch(e){fail(e)}}
async function paste(){try{const s=await api<string>('clipboard');batch.value=s.trim().includes('\n');text.value=s.trim();error.value=''}catch(e){fail(e)}}
async function parse(url?:string){
 if(busy.value)return
 if(url){text.value=url;batch.value=false;change('new')}
 if(!text.value.trim()){error.value='请先粘贴一个链接或 BV 号';return}
 const version=editVersion
 busy.value=true
 clearResult()
 try{
  const v=await api<Catalog>('parse',{text:text.value})
  if(version!==editVersion)return
  sync(v,true,true)
  warnings.value=v.warnings||[]
 }catch(e){if(version===editVersion)error.value=msg(e)}
 finally{busy.value=false}
}
function pick(mode:string){
 const inRange=new Set<number>()
 if(mode==='range'){
   for(const part of range.value.replaceAll('，',',').split(',')){
    const m=/^\s*(\d+)(?:\s*-\s*(\d+))?\s*$/.exec(part)
    if(!m||+m[1]<1||+(m[2]||m[1])>checks.value.length||+(m[2]||m[1])<+m[1]){ElMessage.warning('请输入列表中的序号，例如 1-5,8');return}
    for(let i=+m[1];i<=+(m[2]||m[1]);i++)inRange.add(i)
   }
 }
 const rows=cat.value?.rows||[]
 checks.value=rows.map((row,i)=>!row.busy&&(mode==='range'?inRange.has(i+1):mode==='all'?true:mode==='invert'?!checks.value[i]:mode==='new'?!row.done:false))
}
async function add(){
 if(!cat.value||busy.value||adding.value||!indices.value.length)return
 adding.value=true
 try{
  const count=await api<number>('add',{id:cat.value.id,indices:indices.value})
  if(count){ElMessage.success('已加入 '+count+' 个任务');change('queue');await refresh()}
  else ElMessage.info('所选曲目已在队列或下载历史中')
  sync(await api<Catalog>('catalog'),true)
 }catch(e){fail(e)}finally{adding.value=false}
}
async function action(action:string,id=''){
 if(action==='remove'){
  try{await ElMessageBox.confirm('移除记录和未完成的临时文件，已导出的音频会保留。','确认移除',{confirmButtonText:'移除',cancelButtonText:'取消'})}catch{return}
 }
 await safe('action',{id,action});await refresh()
}
function askClear(){
 if(page.value!=='history'||filtering.value||!jobs.value.length)return
 clearIds.value=jobs.value.map(j=>j.id)
 clearOpen.value=true
}
async function confirmClear(){
 if(!clearOpen.value||!clearIds.value.length)return
 clearOpen.value=false
 await safe('action',{action:'clear',id:'',historyIds:clearIds.value})
 await refresh()
}
function show(j:Job,play=false){safe('show',{id:j.id,play})}
async function login(){
 if(opening.value||checking.value)return
 opening.value=true
 loginFeedback.value=''
 try{
  await api('login')
  waiting.value=true
 }catch(e){loginFeedback.value=msg(e)}
 finally{opening.value=false}
}
async function check(manual=false){
 if(!waiting.value||checking.value||opening.value)return
 checking.value=true
 try{
  const r=await api<'ok'|'waiting'|'closed'>('check',{remember:remember.value})
  if(r==='waiting'){
   if(manual)loginFeedback.value='暂未检测到登录。请在手机上确认登录，并保持 B 站窗口打开。'
   return
  }
  waiting.value=false
  if(r==='closed'){
   loginFeedback.value='登录窗口已关闭，未获取到登录状态。请重新打开登录页。'
   return
  }
  loginFeedback.value=''
  auth.value=false
  ElMessage.success('已获取登录信息，正在验证账号')
  await refresh()
  if(error.value.includes('登录')&&text.value)await parse()
 }catch(e){
  waiting.value=false
  loginFeedback.value=msg(e)
  if(!auth.value)fail(e)
 }finally{checking.value=false}
}
function checkOnFocus(){void check()}
async function logout(switching=false){
 if(switching){
  try{await ElMessageBox.confirm('将退出当前账号、移除已保存的登录信息并暂停队列。登录新账号后可手动继续。','切换账号',{confirmButtonText:'退出并登录',cancelButtonText:'取消'})}catch{return}
 }
 try{await api('logout')}catch(e){fail(e);await refresh();return}
 clearProfile()
 waiting.value=false;auth.value=switching;remember.value=false;loginFeedback.value=''
 await refresh()
 if(switching)await login()
}
const watchingQueue=computed(()=>page.value==='queue'&&!!state.value?.active)
function scheduleRefresh(){
 clearInterval(timer)
 timer=window.setInterval(refresh,watchingQueue.value?300:1100)
}
watch(watchingQueue,scheduleRefresh)
onMounted(()=>{
 refresh()
 scheduleRefresh()
 loginTimer=window.setInterval(check,1100)
 window.addEventListener('focus',checkOnFocus)
})
onUnmounted(()=>{
 clearInterval(timer)
 clearInterval(loginTimer)
 window.removeEventListener('focus',checkOnFocus)
})
</script>
<template>
<div class="shell">
 <aside>
  <div class="brand" data-tauri-drag-region><span class="logo"><AudioLines :size="23" :stroke-width="2.5"/></span>BiliAudio</div>
  <nav>
   <button v-for="n in nav" :key="n.id" :class="{active:page===n.id}" @click="change(n.id)"><component :is="n.icon" :size="18"/>{{n.label}}<small v-if="n.id==='queue'&&state?.active">{{state.active}}</small></button>
  </nav>
  <div class="spacer"></div>
  <nav><button @click="safe('folder')"><FolderOpen/>保存目录</button><button @click="safe('help')"><CircleHelp/>操作手册<ArrowUpRight class="end" :size="14"/></button><button :class="{active:page==='settings'}" @click="change('settings')"><Settings2/>偏好设置</button></nav>
 </aside>
 <main>
  <header data-tauri-drag-region><strong>{{pages}}</strong><button class="account" @click="openAccount">
   <img v-if="user?.avatar&&!avatarError" class="avatar" :src="user.avatar" alt="" referrerpolicy="no-referrer" @error="avatarError=true">
   <UserRound v-else :size="15"/><span>{{accountLabel}}</span><ChevronDown :size="13"/>
  </button></header>
  <div v-if="state?.notice" class="note"><TriangleAlert/>{{state.notice}}<button :disabled="filtering" @click="action('resume')">继续队列</button></div>
  <section v-if="page==='new'" class="view">
   <div class="hero" :class="{compact:cat}">
    <Art v-if="!cat"/>
    <template v-if="!cat"><h1>把视频，存成声音</h1><p>粘贴 B 站视频或合集链接，提取音频到本机。</p></template>
    <div class="input" :class="{multi:batch}">
     <Link2 :size="19"/>
     <textarea v-if="batch" v-model="text" rows="3" placeholder="每行一个视频链接、BV 号或合集地址" @keydown.meta.enter.prevent="parse()" @keydown.ctrl.enter.prevent="parse()"/>
     <input v-else v-model="text" placeholder="粘贴视频链接、BV 号或合集地址" @keydown.enter="parse()" @paste="e=>{const t=e.clipboardData?.getData('text')||'';if(t.trim().includes('\n')){e.preventDefault();batch=true;text=t.trim()}}"/>
     <button v-if="text" title="清空" @click="text=''"><X :size="17"/></button>
     <button class="paste" title="粘贴" @click="paste"><ClipboardPaste :size="17"/></button>
     <button class="primary" :disabled="busy" @click="parse()"><LoaderCircle v-if="busy" class="spin"/>{{busy?'解析中':'解析'}}<ArrowRight v-if="!busy" :size="16"/></button>
    </div>
    <div class="row herofoot"><button @click="batch=!batch"><Layers3 :size="15"/>{{batch?'切换单条':'批量粘贴'}}</button><span class="spacer"></span><span>{{batch?'每行一个链接，Ctrl / ⌘ + Enter 解析':'支持短链接、多 P 和系列'}}</span></div>
   </div>
   <div v-if="error||warnings.length" class="note"><TriangleAlert/>{{error||warnings.join('　')}}<button v-if="(error+warnings.join()).includes('登录')" @click="auth=true">登录</button></div>
   <div v-if="opts" class="options row">
    <span>格式</span><div class="seg"><button v-for="f in (['mp3','m4a'] as const)" :key="f" :class="{on:opts.format===f}" @click="prefs({format:f})">{{f.toUpperCase()}}</button></div>
    <span>码率</span><el-select :model-value="opts.rate" style="width:112px" @change="v=>prefs({rate:v})"><el-option v-for="r in [128,192,320]" :key="r" :label="r+' kbps'" :value="r"/></el-select>
    <span class="spacer"></span><button :title="opts.dir" @click="choose"><FolderOpen :size="16"/><span class="path">{{opts.dir.split(/[\\/]/).pop()}}</span></button><button title="更多设置" @click="more=!more"><Settings2 :size="17"/></button>
   </div>
   <div v-if="more&&opts" class="row extra"><el-checkbox :model-value="opts.cover" @change="v=>prefs({cover:!!v})">写入封面</el-checkbox><el-checkbox :model-value="opts.number" @change="v=>prefs({number:!!v})">自动编号</el-checkbox><el-checkbox :model-value="opts.skip" @change="v=>prefs({skip:!!v})">跳过已下载</el-checkbox></div>
   <template v-if="cat&&current">
    <div class="row title"><h2>{{ current.album|| (cat.rows.length===1?'解析结果':'批量解析结果') }}</h2><small>{{cat.rows.length}} 项</small><span class="spacer"></span><button v-if="current.related" class="link" @click="parse(current.related)">查看所属合集<ChevronRight :size="14"/></button></div>
    <div v-if="cat.rows.length>1" class="row toolbar">
     <button @click="pick('all')">全选</button><button @click="pick('invert')">反选</button><button @click="pick('new')">仅未下载</button><span class="spacer"></span>
     <input v-model="range" placeholder="如 1-5,8" @keydown.enter="pick('range')"/><button @click="pick('range')">选取范围</button>
    </div>
    <div class="list">
     <label v-for="(r,i) in cat.rows" :key="r.item.bv+':'+r.item.part" class="row track" :class="{dim:r.busy}">
      <el-checkbox v-model="checks[i]" :disabled="r.busy" :aria-label="r.item.title"/>
      <small class="idx">{{String(i+1).padStart(2,'0')}}</small>
      <div class="cover"><Music2/><img v-if="r.item.cover" :src="r.item.cover" loading="lazy" referrerpolicy="no-referrer" @error="e=>(e.target as HTMLImageElement).style.display='none'"></div>
      <div class="meta"><b :title="r.item.title">{{r.item.title}}</b><small>{{r.item.artist||r.item.bv}}<span v-if="r.item.album"> · {{r.item.album}}</span></small></div>
      <span v-if="r.busy||r.done" class="ok">{{r.busy?'队列中':'已下载'}}</span>
      <button v-if="cat.rows.length>1" title="单独解析此视频，查看全部分 P" @click.prevent="parse(r.item.bv)"><SquareArrowOutUpRight :size="14"/></button><small>{{duration(r.item.duration)}}</small>
     </label>
    </div>
    <div class="bottom row"><b>已选 {{indices.length}} 项</b><small>{{estimate}}</small><span class="spacer"></span><button class="primary" :disabled="adding||!indices.length" @click="add"><Download :size="16"/>开始下载</button></div>
   </template>
   <template v-else>
    <div class="row title"><h2>最近任务</h2><span class="spacer"></span><button @click="change('queue')">下载队列<ChevronRight :size="15"/></button></div>
    <div v-if="!state?.jobs.length" class="empty"><div class="glyph"><Headphones :size="26"/></div><b>{{busy?'正在获取视频信息…':'还没有下载任务'}}</b><p>{{busy?'大型合集会分页加载，请稍候。':'解析后可选择分集、音质和保存位置。'}}</p></div>
    <button v-for="j in state?.jobs.slice(0,4)" :key="j.id" class="row track" @click="change(j.status==='done'?'history':'queue')"><FileAudio2/><div class="meta"><b>{{j.track.title}}</b><small>{{j.options.format.toUpperCase()}} · {{j.options.rate}} kbps</small></div><small>{{statusText(j)}}</small><ChevronRight :size="15"/></button>
   </template>
  </section>
  <section v-else-if="page==='settings'&&opts" class="view settings">
    <h2>文件保存</h2>
    <div class="row"><div class="meta"><b>保存目录</b><small :title="opts.dir">{{opts.dir}}</small></div><button class="outline" @click="choose">更改</button></div>
    <div class="row"><div class="meta"><b>写入封面</b><small>封面不可用时仍保留音频。</small></div><el-switch :model-value="opts.cover" @change="v=>prefs({cover:!!v})"/></div>
    <div class="row"><div class="meta"><b>自动编号</b><small>为合集和多 P 视频的文件名添加序号。</small></div><el-switch :model-value="opts.number" @change="v=>prefs({number:!!v})"/></div>
    <div class="row"><div class="meta"><b>跳过已下载</b><small>按目录、曲目、格式和码率识别已导出的文件。</small></div><el-switch :model-value="opts.skip" @change="v=>prefs({skip:!!v})"/></div>
    <h2>任务</h2>
    <div class="row"><div class="meta"><b>同时下载</b><small>网络不稳定时建议改为 1 个任务。</small></div><el-select :model-value="opts.concurrency" style="width:108px" @change="v=>prefs({concurrency:v})"><el-option v-for="r in [1,2]" :key="r" :label="r+' 个任务'" :value="r"/></el-select></div>
    <div class="row"><div class="meta"><b>BiliAudio 1.1.4 · 本地版</b><small>仅处理你有权下载和转换的内容。转码不会提升源音质。</small></div><button @click="safe('help')">操作手册<ArrowUpRight :size="14"/></button></div>
  </section>
  <section v-else :key="page" class="view">
   <div class="queue-head">
   <div class="row actions">
    <el-input v-model="search" clearable placeholder="搜索标题、合集或 UP 主" style="width:236px"><template #prefix><Search :size="15"/></template></el-input>
    <span class="spacer"></span>
    <template v-if="page==='queue'">
     <button v-if="state?.failed" :disabled="filtering" @click="action('retry')">重试失败项</button>
     <button :disabled="filtering||!state?.canPause" @click="action('pause')"><Pause/>全部暂停</button>
     <button class="outline" :disabled="filtering||!state?.canResume" @click="action('resume')"><Play/>全部继续</button>
    </template>
    <button v-else :disabled="filtering||!jobs.length" @click="askClear"><Trash2/>清空历史</button>
   </div>
   <div v-if="page==='queue'&&queue?.total" class="summary">
    <div class="row">
     <b>已完成 {{queue.completed}} / {{queue.total}}</b>
     <small v-if="queue.running">{{queue.running}} 项进行中</small>
     <small v-if="state?.failed" class="bad">{{state.failed}} 项失败</small>
     <span class="spacer"></span>
     <small>{{Math.floor(queue.completed*100/queue.total)}}%</small>
    </div>
    <div class="total-bar" role="progressbar" aria-label="本轮队列完成数" :aria-valuenow="queue.completed" :aria-valuemax="queue.total" aria-valuemin="0"><i :style="{width:queue.completed*100/queue.total+'%'}"/></div>
   </div>
   </div>
   <p class="filter-hint" v-if="filtering">{{page==='history'?'清除搜索后才能清空全部历史。':'清除搜索后才能批量操作队列。'}}</p>
   <div v-if="page==='queue'&&!filtering&&!jobs.length&&queue?.total&&queue.completed===queue.total" class="empty"><div class="glyph"><Check/></div><b>本轮任务已全部完成</b><button class="link" @click="change('history')">查看下载历史<ArrowRight :size="15"/></button></div>
   <div v-else-if="!jobs.length" class="empty"><div class="glyph"><FileAudio2 :size="25"/></div><b>{{search?'没有匹配的任务':page==='queue'?'队列里没有任务':'还没有下载记录'}}</b><button v-if="!search" class="link" @click="change('new')">去提取音频<ArrowRight :size="15"/></button></div>
   <div v-for="j in jobs" :key="j.id" class="row track job">
    <div class="cover"><FileAudio2/><img v-if="j.track.cover" :src="j.track.cover" referrerpolicy="no-referrer" loading="lazy" @error="e=>(e.target as HTMLImageElement).style.display='none'"></div>
    <div class="meta"><b :title="j.file||j.track.title">{{j.track.title}}</b>
     <small>{{j.options.format.toUpperCase()}} · {{j.options.rate}} kbps · {{j.track.artist||j.track.bv}} · {{new Date(j.created*1000).toLocaleDateString()}}</small>
     <p v-if="j.message" class="reason">{{j.message}}</p>
     <div v-if="j.status==='running'" class="transfer">
      <div :key="j.stage" class="bar" :class="{encoding:j.stage==='transcoding',indeterminate:!j.progressKnown}" role="progressbar" :aria-label="j.label" :aria-valuenow="j.progressKnown?j.progress:undefined" aria-valuemin="0" aria-valuemax="100"><i :style="j.progressKnown?{width:j.progress+'%'}:undefined"/></div>
      <small v-if="j.downloadedBytes">{{j.totalBytes?'':'已下载 '}}{{sizeText(j.downloadedBytes)}}<template v-if="j.totalBytes"> / {{sizeText(j.totalBytes)}}</template><template v-if="j.bytesPerSecond!=null"> · {{sizeText(j.bytesPerSecond)}}/s</template></small>
     </div>
    </div>
    <small class="job-status" :class="{ok:j.status==='done',bad:j.status==='failed'}">
     <LoaderCircle v-if="j.status==='running'&&!j.progressKnown" :size="14" class="spin" aria-hidden="true"/>{{statusText(j)}}
    </small>
    <div class="row buttons">
     <template v-if="j.status==='done'"><button title="播放" @click="show(j,true)"><Play/></button><button title="打开所在文件夹" @click="show(j)"><FolderOpen/></button></template>
     <button v-else-if="j.status==='auth'" @click="openAccount">登录</button>
     <button v-else-if="j.status==='paused'" title="继续" @click="action('resume',j.id)"><Play/></button>
     <button v-else-if="['failed','missing'].includes(j.status)" title="重试" @click="action('retry',j.id)"><RotateCw/></button>
     <button v-else title="暂停" :disabled="j.status==='stopping'" @click="action('pause',j.id)"><Pause/></button>
     <button title="移除" :disabled="['running','stopping'].includes(j.status)" @click="action('remove',j.id)"><X/></button>
    </div>
   </div>
  </section>
 </main>
 <el-dialog v-model="clearOpen" title="清空全部历史" width="426px" align-center @opened="cancelClear?.focus()">
   <p>将移除全部 {{clearIds.length}} 条下载记录，保留本地音频文件。清空后，应用将无法根据这些记录跳过已下载的曲目。</p>
   <template #footer>
    <div class="row clear-actions">
     <button ref="cancelClear" class="outline" @click="clearOpen=false">取消</button>
     <button class="primary" @click="confirmClear">清空 {{clearIds.length}} 条记录</button>
    </div>
   </template>
 </el-dialog>
 <el-dialog v-model="auth" title="B 站账号" width="426px" align-center>
   <template v-if="state?.logged">
    <div v-if="user" class="row identity">
     <img v-if="user.avatar&&!avatarError" class="avatar" :src="user.avatar" referrerpolicy="no-referrer" alt="" @error="avatarError=true">
     <div v-else class="avatar"><UserRound/></div>
     <div class="meta"><b :title="user.name">{{user.name}}</b>
      <small>UID {{user.uid}}<template v-if="user.level!=null"> · Lv.{{user.level}}</template><template v-if="user.vip"> · 大会员</template></small>
     </div>
    </div>
    <p v-if="loadingProfile" role="status">正在向 B 站验证登录状态…</p>
    <p v-else-if="profileError" role="status">{{profileError}}</p>
    <p v-else-if="expired" class="bad" role="status">B 站登录已失效，请重新登录。</p>
    <p>{{state.remember?'登录凭据保存在系统凭据存储。':'应用退出后需要重新登录。'}}退出登录会暂停队列。</p>
    <div class="row login-actions">
     <button :disabled="loadingProfile" @click="getProfile"><RotateCw :size="14"/>刷新资料</button>
     <button class="outline" @click="logout(true)">{{expired?'重新登录':'切换账号'}}</button>
     <button class="outline" @click="logout()"><LogOut :size="15"/>退出登录</button>
    </div>
   </template>
   <template v-else>
    <p>公开内容可以直接解析。需要登录时，在 B 站官方页面扫码，并在手机上确认登录。请等待窗口自动关闭。</p>
    <p>应用仅在本机使用 B 站会话。登录不会改变账号的内容访问权限。</p>
    <el-checkbox v-model="remember" :disabled="waiting||opening">使用系统凭据存储记住登录状态</el-checkbox>
    <div v-if="waiting||loginFeedback" class="note" role="status">{{loginFeedback||'正在检测登录状态。已在手机上确认？可以手动检查。'}}</div>
    <div class="row login-actions">
     <button :class="waiting?'outline':'primary'" :disabled="opening||checking" @click="login">{{waiting?'回到登录窗口':'打开 B 站登录页'}}<ArrowUpRight :size="16"/></button>
     <button v-if="waiting" class="primary" :disabled="checking||opening" @click="check(true)">已扫码，检查登录</button>
    </div>
   </template>
 </el-dialog>
</div>
</template>

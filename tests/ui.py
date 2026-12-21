"""Run against a local Vite server on port 4189. IPC is isolated from user data."""
from playwright.sync_api import expect, sync_playwright

with sync_playwright() as pw:
    b = pw.chromium.launch(channel="chrome", headless=True)
    p = b.new_page(viewport={'width': 1100, 'height': 760})
    errors = []
    p.on("pageerror", errors.append)
    p.set_default_timeout(6000)
    p.add_init_script("""window.__TAURI_INTERNALS__={invoke:async(_,v)=>{
      const {op,...args}=v.envelope.request;
      const options=window.opt??={dir:'/Music/BiliAudio',format:'mp3',rate:192,concurrency:2,cover:true,skip:true,number:true}
      const rows=['秋日序曲','海边散步','雨后的森林','在山谷里','落日与晚风','夜航'].map((title,i)=>({
        item:{title,artist:'演示音频',album:'自然声音集',bv:'BV'+i,part:i+1,cover:'',duration:210+i*7},
        checked:true,busy:false,done:false}))
      const jobs=(window.statuses||[]).map((status,i)=>({
        status,track:rows[i].item,id:'job'+i,options,created:Math.floor(Date.now()/1000),label:status==="queued"?"等待中":status,...(status==='running'?(window.demo&&i===1?{stage:'resolving',label:'获取音轨',elapsedSeconds:1,progressKnown:false}:window.progress):{})}))
      const queue={total:149,completed:30,running:2}
      const data={options,queue,jobs,logged:!!window.logged,notice:'',active:window.demo?119:jobs.filter(j=>j.status==='running').length,
        failed:jobs.filter(j=>j.status==='failed').length,
        canPause:jobs.some(j=>j.status==='running'),canResume:jobs.some(j=>j.status==='paused')}
      if(op==='parse'&&window.hold)await new Promise(resolve=>{
        window.releaseParse=()=>{window.hold=false;resolve()}
      })
      if(op==='parse'&&args.text==='invalid')return {code:400,msg:'链接无效'}
      const cat={id:'mock',options,rows}
      if(op==='prefs')cat.options=window.opt=args.options
      if(op==='add')window.selection=args.indices
      if(op==='action')window.lastAction=args
      if(op==='check'){
        window.checkCount=(window.checkCount||0)+1
        if(window.checkResult==='error')return {code:10001,msg:'无法读取 B 站登录状态，请重试'}
        if(window.checkResult==='ok')window.logged=true
        return {code:200,data:window.checkResult||'waiting'}
      }
      if(op==='profile'){
        window.profiles=(window.profiles||0)+1
        if(window.profileError)return {code:10001,msg:'network'}
        return {code:200,data:window.expired?{status:'expired'}:{status:'verified',name:'林间来信',uid:'10086',level:5,vip:true,avatar:'data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%2250%22 height=%2250%22%3E%3Ccircle cx=%2225%22 cy=%2225%22 r=%2225%22 fill=%22%23f79356%22/%3E%3C/svg%3E'}}
      }
      if(op==='logout')window.logged=false
      return {code:200,data:op==='state'?data:op==='add'?args.indices.length:cat}
    }}""")
    p.goto('http://127.0.0.1:4189')
    p.wait_for_selector('.options')
    p.screenshot(path='.build/home.png')

    def button(label):
        return p.get_by_role("button", name=label, exact=True)

    link = p.locator('.input input')
    parse = p.locator('.input .primary')
    start = p.locator('.bottom .primary')
    link.fill('BV1iy411i7ab')
    parse.click()
    expect(p.locator('.list .track')).to_have_count(6)
    p.screenshot(path='.build/selection.png')
    link.fill('invalid')
    expect(start).to_have_count(0)
    button('M4A').click()
    expect(p.locator('.seg .on')).to_have_text("M4A")
    expect(start).to_have_count(0)
    parse.click()
    expect(p.locator('.note')).to_contain_text('链接无效')
    expect(start).to_have_count(0)

    link.fill('BV1iy411i7ab')
    p.evaluate('window.hold=true')
    parse.click()
    p.wait_for_function('!!window.releaseParse')
    link.fill('BV1Cb42147Kf')
    p.evaluate('window.releaseParse()')
    expect(parse).to_be_enabled()
    expect(start).to_have_count(0)
    parse.click()
    expect(start).to_be_enabled()
    p.locator('button[title="清空"]').click()
    expect(start).to_have_count(0)
    link.fill('BV1iy411i7ab')
    parse.click()
    expect(start).to_be_enabled()
    button("批量粘贴").click()
    expect(start).to_have_count(0)
    button("切换单条").click()
    parse.click()
    p.locator('.toolbar input').fill('2-4,6')
    p.locator('.toolbar input').press('Enter')
    start.click()
    p.wait_for_function('!!window.selection')
    assert p.evaluate('window.selection') == [1, 2, 3, 5]
    print("PASS input, delayed response, selection and queue")

    search = p.locator('.actions input')
    pause, resume, clear = button('全部暂停'), button('全部继续'), button('清空历史')
    expect(pause).to_be_disabled()
    expect(resume).to_be_disabled()
    p.locator('nav').get_by_text('下载历史').click()
    expect(clear).to_be_disabled()
    p.evaluate("window.statuses=['done','missing','running','paused','failed']")
    expect(p.locator('.track.job')).to_have_count(2)
    for query, count in [('秋日', 1), ('不存在', 0)]:
        search.fill(query)
        expect(p.locator('.track.job')).to_have_count(count)
        expect(clear).to_be_disabled()
    search.clear()
    clear.click()
    cancel = button('取消')
    expect(cancel).to_be_focused()
    expect(button('清空 2 条记录')).to_be_visible()
    p.keyboard.press('Enter')
    expect(cancel).to_be_hidden()
    assert p.evaluate("window.lastAction") is None
    clear.click()
    expect(cancel).to_be_focused()
    button('清空 2 条记录').click()
    expect(cancel).to_be_hidden()
    assert p.evaluate('window.lastAction') == {'action': 'clear', 'id': '', 'historyIds': ['job0', 'job1']}
    p.locator('nav').get_by_text('下载队列').click()
    expect(p.locator('.track.job')).to_have_count(3)
    for item in [pause, resume, button('重试失败项')]:
        expect(item).to_be_enabled()
    search.fill('雨后')
    expect(p.locator('.track.job')).to_have_count(1)
    for item in [pause, resume, button('重试失败项')]:
        expect(item).to_be_disabled()
    print("PASS empty lists, filtered actions, safe cancellation and scoped confirmation")

    p.set_viewport_size({'width': 890, 'height': 635})
    job = p.locator('.track.job')
    status = job.locator('.job-status')
    bar = job.get_by_role('progressbar')

    def progress(stage, label, **fields):
        p.evaluate("value=>{window.progress=value}", dict(stage=stage, label=label, **fields))

    expect(p.locator('.summary')).to_contain_text('已完成 30 / 149')
    expect(p.locator('.total-bar')).to_have_attribute('aria-valuenow','30')
    progress('resolving', '获取音轨', elapsedSeconds=8, progress=98, progressKnown=False)
    expect(status).to_have_text('获取音轨 · 00:08')
    expect(bar).to_be_visible()
    assert bar.get_attribute('aria-valuenow') is None
    expect(status.locator('.spin')).to_be_visible()
    p.screenshot(path='.build/progress-preparing.png')
    progress('connecting', '连接中', elapsedSeconds=10)
    expect(status).to_have_text('连接中 · 00:10')
    progress('downloading', '下载中', downloadedBytes=1024, progressKnown=False)
    expect(job.locator('.transfer')).to_have_text('已下载 1.0 KB')
    expect(bar).to_be_visible()
    assert bar.get_attribute('aria-valuenow') is None
    progress('downloading', '下载中', downloadedBytes=1024, totalBytes=1024000, progress=0.1, progressKnown=True)
    expect(status).to_have_text('下载中 <1%')
    progress('downloading', '下载中', downloadedBytes=8100000, totalBytes=10000000, bytesPerSecond=3500000, progress=81, progressKnown=True)
    expect(bar).to_have_attribute('aria-valuenow', '81')
    expect(status).to_have_text('下载中 81%')
    expect(job.locator('.transfer')).to_have_text('8.1 MB / 10.0 MB · 3.5 MB/s')
    p.wait_for_function("""()=>{const b=document.querySelector('.job .bar');return b&&Math.abs(b.firstChild.getBoundingClientRect().width/b.getBoundingClientRect().width-.81)<.002}""")
    p.screenshot(path='.build/progress-transfer.png')
    progress('downloading', '下载中', downloadedBytes=9995000, totalBytes=10000000, progress=99.95, progressKnown=True)
    expect(status).to_have_text('下载中 99%')
    progress('transcoding', '转码中', progress=24, progressKnown=True)
    expect(status).to_have_text('转码中 24%')
    expect(bar).to_have_attribute('aria-valuenow', '24')
    expect(job.locator('.transfer small')).to_have_count(0)
    progress('saving', '保存中', progressKnown=False)
    expect(status).to_have_text('保存中')
    expect(bar).to_be_visible()
    assert bar.get_attribute('aria-valuenow') is None
    print('PASS startup, unknown size, first bytes, precise download percentage and separate conversion')
    button("偏好设置").click()
    expect(p.locator('.settings')).to_be_visible()
    p.locator('.account').click()
    expect(p.get_by_text('打开 B 站登录页')).to_be_visible()
    open_login = button('打开 B 站登录页')
    account = p.locator('.account')
    open_login.click()
    expect(account).to_have_text('等待登录确认')
    button('已扫码，检查登录').click()
    expect(p.get_by_role('status')).to_contain_text('暂未检测到登录')
    p.evaluate("window.checkResult='closed'")
    expect(open_login).to_be_visible()
    expect(p.get_by_role('status')).to_contain_text('登录窗口已关闭')
    expect(account).to_have_text('登录 B 站')
    p.evaluate("window.checkResult='error'")
    open_login.click()
    expect(p.get_by_role('status')).to_contain_text('无法读取')
    p.evaluate("window.checkResult='waiting'")
    open_login.click()
    expect(button('已扫码，检查登录')).to_be_visible()
    p.evaluate("window.checkResult='ok'")
    expect(account).to_have_text('林间来信')
    expect(account.locator('img')).to_be_visible()
    expect(p.get_by_role('dialog')).to_be_hidden()
    account.click()
    expect(p.locator('.identity')).to_contain_text('UID 10086 · Lv.5 · 大会员')
    p.locator('.el-message').last.wait_for(state="hidden")
    p.screenshot(path='.build/114/account.png',animations='disabled')
    assert p.evaluate('window.profiles')==1
    p.evaluate("window.profileError=true")
    button('刷新资料').click()
    expect(p.get_by_role('status')).to_contain_text('暂时无法验证')
    expect(account).to_have_text('林间来信')
    p.evaluate("window.profileError=false;window.expired=true")
    button('刷新资料').click()
    expect(account).to_have_text('登录已失效')
    expect(button('重新登录')).to_be_visible()
    p.evaluate("window.expired=false")
    button('刷新资料').click()
    button('切换账号').click()
    button('取消').click()
    expect(account).to_have_text('林间来信')
    p.evaluate("window.checkResult='waiting'")
    button('切换账号').click()
    button('退出并登录').click()
    expect(account).to_have_text('等待登录确认')
    p.evaluate("window.checkResult='ok'")
    expect(account).to_have_text('林间来信')
    p.locator('nav').get_by_text('下载队列').click()
    p.evaluate("window.demo=true;window.statuses=['running','running','queued','queued','queued','queued']")
    progress('downloading','下载中',downloadedBytes=8100000,totalBytes=10000000,bytesPerSecond=3500000,progress=81,progressKnown=True)
    expect(p.locator('.track.job')).to_have_count(6)
    expect(p.locator('.job .bar')).to_have_count(2)
    assert p.locator('.view').evaluate('(v)=>v.scrollWidth===v.clientWidth')
    p.locator('.el-message').last.wait_for(state="hidden")
    p.screenshot(path='.build/114/small.png')
    p.set_viewport_size({'width':1100,'height':760})
    p.screenshot(path='.build/114/queue.png')
    account.click()
    button('退出登录').click()
    expect(account).to_have_text('登录 B 站')
    expect(p.get_by_role('dialog')).to_be_hidden()
    assert not errors, errors
    print('PASS settings, manual login check, closure, read failure, retry, success and logout')
    b.close()

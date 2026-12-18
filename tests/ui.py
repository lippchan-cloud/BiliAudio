from playwright.sync_api import sync_playwright
with sync_playwright() as pw:
 b=pw.chromium.launch(channel="chrome",headless=True)
 p=b.new_page(viewport={'width':1100,'height':760})
 p.on("pageerror",lambda e:print("ERROR",e))
 p.add_init_script("""window.__TAURI_INTERNALS__={invoke:async(_,v)=>{
 const {op,...args}=v.envelope.request;
 const options=window.opt??={dir:'/Music/BiliAudio',format:'mp3',rate:192,concurrency:2,cover:true,skip:true,number:true}
 const data={options,jobs:[],logged:false,notice:'',active:0,failed:0};
 const rows=['秋日序曲','海边散步','雨后的森林','在山谷里','落日与晚风','夜航'].map((title,i)=>({item:{title,artist:'演示音频',album:'自然声音集',bv:'BV'+i,part:i+1,cover:'',duration:210+i*7},checked:true,busy:false,done:false}))
 const cat={id:'mock',options,rows}
 if(op==='prefs')cat.options=window.opt=args.options
 if(op==='add')window.selection=args.indices
 return {code:200,data:op==='state'?data:op==='add'?args.indices.length:cat}
}}""")
 p.goto('http://127.0.0.1:4189')
 p.wait_for_selector('.hero',timeout=5500)
 p.wait_for_timeout(320)
 p.screenshot(path='.build/home.png')
 p.locator('.input input').fill('BV1iy411i7ab')
 p.locator('.input .primary').click()
 p.wait_for_selector('.track')
 p.screenshot(path='.build/selection.png')
 p.locator('.toolbar input').fill('2-4,6')
 p.locator('.toolbar input').press('Enter')
 p.locator('.bottom .primary').click()
 p.wait_for_timeout(200)
 assert p.evaluate('window.selection')==[1,2,3,5]
 p.set_viewport_size({'width':890,'height':635})
 p.get_by_text("偏好设置",exact=True).first.click()
 assert p.locator('.settings').is_visible()
 p.locator('.account').click()
 p.get_by_text('打开 B 站登录页').wait_for(state="visible")
 print('UI ok')
 b.close()

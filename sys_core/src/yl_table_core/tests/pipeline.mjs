// 用打包后的真实 WASM 时钟和 Grid 回放滚动；模拟离屏任务耗时，
// 避免把显示器刷新率和测试机负载误当作缓存算法的性能。
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {Worker as NodeWorker} from 'node:worker_threads'
const html=readFileSync(new URL('../target/yl-table.html',import.meta.url),'utf8')
const code=html.split('<script type="module">')[1].split('</script>')[0]
const [,bindings,src,display]=[...code.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)].map(m=>m[1])
const binary=code.match(/fetch\('(data:application\/wasm;base64,[^']+)'/)[1]
const module=await WebAssembly.compile(await (await fetch(binary)).arrayBuffer())
const api=await import(bindings)
await api.default({module_or_path:module})
const pipeline=await import(src)
assert.equal(typeof (await import(display)).startDisplay,'function')
const {FrameCache,createWorker}=pipeline
const options={width:1200,height:600,rows:10000,cols:100,w:200,h:50,padX:400,padY:300}
const view={x:0,y:0,selection:[0,0,0,0],progress:0}
const clock=new api.PresentationClock(true)
const cache=new FrameCache(api,options)
let jobs=0, presented=0, misses=0, finish=0
for(let i=0;i<1200;i++){
  const now=Math.round(i*1000/120)
  view.y=i*8
  if(clock.delay_ms(now)>0) continue
  if(cache.job && now>=finish) cache.complete({},view.x,view.y)
  if(cache.request({...view,now})){
    jobs++
    finish=now+(i===0?0:40)
    if(!i) cache.complete({},0,0)
  }
  const y=cache.current.y
  if(view.y<y || view.y>y+600) misses++
  clock.submitted(now)
  presented++
}
assert.equal(presented,1200)
assert.equal(misses,0)
assert.ok(jobs<80)
console.log({presented,jobs,misses})

// 每帧斜向前进，随后反向并停下。对比相同轨迹在有无速度预测时的露底帧数。
function replay(predict){
  const frames=new FrameCache(api,options)
  let missing=0,due=0
  for(let i=0;i<201;i++){
    const step=Math.min(i,200-i)
    const x=step*36,y=step*48,now=i*1000/120
    if(frames.job&&i>=due) frames.complete({ms:40},x,y)
    const work=frames.request({...view,x,y,now:predict?now:undefined})
    if(work){
      assert.ok(work.x<=x&&work.y<=y&&x<=work.x+800&&y<=work.y+600)
      due=i+5
      if(!i) frames.complete({},x,y)
    }
    const current=frames.current
    if(x<current.x||x>current.x+800||y<current.y||y>current.y+600) missing++
  }
  return missing
}
const normal=replay(false),predicted=replay(true)
console.log({normal,predicted})
assert.ok(predicted<normal)
// 此项只度量 Rust 生成内容、拼接及导出字符串，不包含文字排版或 WebGPU。
const sourceGrid=new api.Grid(10000,100,165,40)
const samples=[]
for(let i=0;i<1100;i++){
  const r=i*73%9900
  sourceGrid.select(r,0,false)
  sourceGrid.select(r+25,10,true)
  const start=performance.now()
  const text=sourceGrid.demo_copy(17)
  const ms=performance.now()-start
  assert.ok(text.length>0)
  if(i>=100) samples.push(ms)
}
samples.sort((a,b)=>a-b)
console.log('WASM 286 格内容导出中位 / P95 毫秒',samples[499].toFixed(3),samples[949].toFixed(3))
sourceGrid.free()
const saved=new api.Grid(100,10,200,50)
saved.edit(4,2,'保留')
const edits=[]
saved.visit_edits((...item)=>edits.push(item))
assert.deepEqual(edits,[[4,2,'保留']])

// 模拟快速跳转和错过时机的结果。主线程只保留最后一个位置，写操作不能合并丢失。
const pending=new FrameCache(api,options)
view.y=0
pending.request(view)
let closed=0
for(let i=0;i<100;i++){
  view.y+=300
  assert.equal(pending.request(view),null)
}
assert.equal(pending.complete({bitmap:{close(){closed++}}},0,view.y),false)
assert.equal(closed,1)
const job=pending.request(view)
assert.ok(job.y<=view.y && job.y>=view.y-600)
pending.update({type:'edit',row:600,col:0,text:'编辑'})
assert.equal(pending.complete({},0,view.y),false)
assert.equal(pending.request(view).changes.length,1)

// Node 使用真实后台线程执行网页的 Worker 入口，只替换浏览器专有画布和 GPU。
// 在后台模拟繁忙计算，校验主线程仍能发起新的任务、接收可转移结果。
globalThis.Worker=class{
  constructor(url){
    this.code=fetch(url).then(r=>r.text())
  }
  async postMessage(msg,list){
    if(!this.node){
      const workerCode=await this.code
      if(this.node){this.node.postMessage(msg,list);return}
      this.node=new NodeWorker(`
        const {parentPort}=require('node:worker_threads')
        globalThis.self={navigator:{gpu:true},postMessage:(data,list)=>parentPort.postMessage(data,list)}
        globalThis.OffscreenCanvas=class{
          constructor(w,h){this.width=w;this.height=h}
          transferToImageBitmap(){return new ArrayBuffer(4)}
        }
        ${workerCode}
        parentPort.on('message',data=>self.onmessage({data}))
      `,{eval:true})
      this.node.on('message',data=>this.onmessage({data}))
      this.node.on('error',err=>this.onerror(err))
    }
    this.node.postMessage(msg,list)
  }
  terminate(){this.node?.terminate()}
}
const stub=`
  import init,{Grid,FontLibrary} from '${bindings}'
  export {init as default,Grid,FontLibrary}
  export class WebTable {
    static create(){return {snapshot(){const end=performance.now()+40;while(performance.now()<end){};return 1}}}
  }
  Grid.prototype.draw_demo=function(table,progress){
    if(this.hit(0,0)[0]===0 && this.demo_text(0,0,progress)!=='任务编号') throw Error('数据线程返回内容不正确')
    if(this.demo_copy(progress)!=='输入\\t测试') throw Error('编辑增量同步失败')
  }`
const worker=await createWorker({...options,module,bindings:'data:text/javascript;base64,'+Buffer.from(stub).toString('base64')})
try{
  let callback=false
  setTimeout(()=>{callback=true},5)
  const result=await new Promise((resolve,reject)=>{
    worker.onerror=reject
    worker.onmessage=e=>resolve(e.data)
    worker.postMessage({...view,x:0,y:0,selection:[3,4,3,5],changes:[
      {type:'paste',selection:[3,4,3,4],text:'输入\t初值'},
      {type:'edit',row:3,col:5,text:'测试'}
    ]})
  })
  assert.equal(result.error,undefined)
  assert.equal(callback,true)
  assert.equal(result.bitmap.byteLength,4)
  console.log('后台线程、粘贴和编辑增量、过期结果回收测试通过')
} finally {worker.terminate()}

// 真实 Node 工作线程并行执行两个不等高分区，验证每个 Grid 收到一致的编辑记录。
const parallel=await pipeline.parallelWorkers({...options,height:650,module,
  bindings:'data:text/javascript;base64,'+Buffer.from(stub).toString('base64')},api.row_bands(650,50,2))
try{
  assert.deepEqual(parallel.bars.map(b=>[b.top,b.height]),[[0,300],[300,350]])
  const result=await new Promise((resolve,reject)=>{
    parallel.onerror=reject
    parallel.onmessage=({data})=>resolve(data)
    parallel.postMessage({x:0,y:0,selection:[3,4,3,5],progress:0,
      changes:[{type:'paste',selection:[3,4,3,4],text:'输入\t测试'}]})
  })
  assert.equal(result.error,undefined)
  assert.equal(result.cells,2)
  assert.equal(result.bitmap.images.length,2)
  // 线程已完成初始化。排除首次编译时间，记录四帧模拟 CPU 忙等的实际耗时。
  const start=performance.now()
  for(let i=0;i<4;i++){
    await new Promise((resolve,reject)=>{
      parallel.onmessage=({data})=>data.error?reject(Error(data.error)):resolve()
      parallel.onerror=reject
      parallel.postMessage({x:0,y:0,selection:[3,4,3,5],progress:i,changes:[]})
    })
  }
  console.log('双分区并行、编辑同步与合帧通过，8 次 40 ms 模拟计算耗时',Math.round(performance.now()-start),'ms')
}finally{parallel.terminate()}

// 用真实显示调度与模拟图层检查设备像素映射。视口刻意保留不满一格的边缘，
// 确保最终图像尺寸不随裁剪区域缩放，且滚动一物理像素不会变成小数物理像素。
const {startDisplay}=await import(display)
let tick, transfersByDefault=0
globalThis.document={hidden:false,addEventListener(){},removeEventListener(){},
  createElement(){return {style:{},remove(){},transferControlToOffscreen(){transfersByDefault++},getContext(){return {transferFromImageBitmap(){}}}}}}
globalThis.requestAnimationFrame=fn=>{tick=fn;return 1}
globalThis.cancelAnimationFrame=()=>{}
globalThis.OffscreenCanvas=class{}
for(const dpr of [1,1.25,2,2.625,3]){
  let layer
  const grid=new api.Grid(10000,100,200,50)
  const cache=new FrameCache(api,options)
  cache.dpr=dpr
  const canvas={style:{},width:1101,height:579,before(el){layer=el},
    transferControlToOffscreen(){assert.fail('默认模式应保留宿主画布')}}
  const jobs=[]
  const worker={postMessage(job){jobs.push(job)},terminate(){}}
  const instance=await startDisplay({...options,api,canvas,grid,cache,
    pipeline:{createWorker:async config=>{assert.equal(config.outputs,undefined);return worker}},controls:{sync(){}},mobile:true,
    state:{progress:0},params:new URLSearchParams(),$:()=>({}),fail(e){throw e}})
  try{
    assert.equal(transfersByDefault,0)
    assert.equal(layer.style.opacity,'1')
    instance.wake()
    tick(0)
    worker.onmessage({data:{bitmap:{},cells:1}})
    tick(10)
    grid.scroll_to(1,3,canvas.width,canvas.height)
    tick(20)
    assert.ok(Math.abs(parseFloat(layer.style.width)*dpr-layer.width)<1e-6)
    assert.ok(Math.abs(parseFloat(layer.style.height)*dpr-layer.height)<1e-6)
    assert.equal(layer.style.transform,'translate3d('+(-1/dpr)+'px,'+(-3/dpr)+'px,0)')
    const before=layer.style.transform
    for(let i=1;i<=20;i++){
      grid.scroll_to(0,i*10000,canvas.width,canvas.height)
      tick(20+i*10)
    }
    assert.equal(layer.style.transform,before)
    assert.equal(jobs.length,2)
    assert.equal(jobs[1].clip,undefined)
    worker.onmessage({data:{bitmap:{},cells:1}})
    assert.equal(jobs.at(-1).viewY,200000,'后台返回后应立即派发最后位置，不等下一次刷新')
    tick(230)
    worker.onmessage({data:{bitmap:{},cells:1}})
    tick(240)
    assert.equal(jobs.length,3,'最后一个完整帧不得重复补图')
    assert.equal(canvas.style.pointerEvents,'')
    assert.ok(cache.covers(0,200000,canvas.width,canvas.height))
    // 用固定时间验证短停时仍请求下一次显示回调，超时后只保留低频定时器。
    const count=jobs.length
    instance.clock.note_input(250)
    const frame=tick
    tick=null
    frame(749)
    assert.equal(tick,frame)
    instance.clock.note_input(749)
    tick=null
    frame(1248)
    assert.equal(tick,frame)
    tick=null
    frame(1249)
    assert.equal(tick,null)
    assert.equal(jobs.length,count,'静止采样不能触发重复绘制')
  }finally{instance.stop();grid.free()}
}
console.log('五组设备像素比的图层尺寸及滚动位移检查通过')

// 使用真实 WASM 队列和显示回调，固定内容生产时间。模拟 120 Hz 连续跨屏滚动，
// 确认工作线程能跨刷新周期连续运行，不再被每次向上取整到 25 ms 的等待限制。
{
  const grid=new api.Grid(10000,100,200,50)
  const cache=new FrameCache(api,{...options,dpr:1})
  const canvas={style:{},width:1101,height:579,before(){}}
  let now=0,due=Infinity,completed=0
  const worker={postMessage(){assert.equal(due,Infinity);due=now+18},terminate(){}}
  const instance=await startDisplay({...options,api,canvas,grid,cache,
    pipeline:{createWorker:async()=>worker},controls:{sync(){}},mobile:true,
    state:{progress:0},params:new URLSearchParams(),$:()=>({}),fail(e){throw e}})
  try{
    instance.wake()
    for(let i=0;i<=120;i++){
      const raf=i*1000/120
      while(due<=raf){
        now=due
        due=Infinity
        completed++
        worker.onmessage({data:{bitmap:{close(){}},cells:1}})
      }
      now=raf
      grid.scroll_to(0,i*3500,canvas.width,canvas.height)
      tick(now)
    }
    assert.equal(completed,55)
    console.log('模拟 120 Hz、每帧计算 18 ms，1 秒完成',completed,'张完整图')
  }finally{instance.stop();grid.free()}
}

// 直接接管模式必须先转交空白画布。用可转移的 ArrayBuffer 验证 Worker 传输列表，
// 模拟的 WebTable 只允许直接 present，任何旧路径的位图导出都会使测试失败。
{
  const directBindings=`
    import init,{Grid,FontLibrary} from '${bindings}'
    export {init as default,Grid,FontLibrary}
    export class WebTable {
      static create(){return new WebTable()}
      count=1
      add_output(){this.count++}
      present_to(slot){
        if(slot>=this.count||this.count!==3) throw Error('输出槽位分配错误')
        return 7
      }
    }
    Grid.prototype.draw_demo=function(){}`
  const outputs=Array.from({length:3},()=>new ArrayBuffer(4))
  const worker=await createWorker({...options,module,outputs,
    bindings:'data:text/javascript;base64,'+Buffer.from(directBindings).toString('base64')})
  try{
    assert.ok(outputs.every(b=>b.byteLength===0))
    const data=await new Promise((resolve,reject)=>{
      worker.onerror=reject
      worker.onmessage=e=>resolve(e.data)
      worker.postMessage({x:0,y:0,slot:2,changes:[],progress:0,selection:[0,0,0,0]})
    })
    assert.equal(data.error,undefined)
    assert.equal(data.bitmap,null)
    assert.equal(data.bitmapMs,0)
    assert.equal(data.slot,2)
    assert.equal(data.cells,7)
  }finally{worker.terminate()}
}

// 模拟跨帧续派。前台显示槽、已完成槽和下一次写入槽不能重叠。
{
  const grid=new api.Grid(10000,100,200,50)
  const cache=new FrameCache(api,{...options,dpr:1})
  const layers=[],jobs=[]
  let transfers=0
  document.createElement=()=>({style:{},remove(){},
    getContext(){throw Error('画布直绘不允许前端创建绘制上下文')},
    transferControlToOffscreen(){transfers++;return {}}})
  const canvas={style:{},width:1101,height:579,before(el){layers.push(el)},transferControlToOffscreen(){}}
  const worker={postMessage(job){jobs.push(job)},terminate(){}}
  const instance=await startDisplay({...options,api,canvas,grid,cache,
    pipeline:{createWorker:async config=>{assert.equal(config.outputs.length,3);return worker}},
    controls:{sync(){}},mobile:true,state:{progress:0},params:new URLSearchParams('present=direct'),
    $:()=>({}),fail(e){throw e}})
  try{
    assert.equal(transfers,3)
    instance.wake()
    tick(0)
    worker.onmessage({data:{slot:0,cells:1}})
    tick(10)
    assert.equal(layers[0].style.opacity,'1')
    grid.scroll_to(0,10000,1101,579)
    tick(20)
    grid.scroll_to(0,20000,1101,579)
    tick(30)
    worker.onmessage({data:{slot:1,cells:1}})
    assert.deepEqual(jobs.map(j=>j.slot),[0,1,2])
    worker.onmessage({data:{slot:2,cells:1}})
    tick(40)
    assert.deepEqual(layers.map(el=>el.style.opacity),['0','0','1'])
    console.log('直绘画布转交、无位图返回、输出槽隔离和中间帧丢弃通过')
  }finally{instance.stop();grid.free()}
}

// 桌面直绘模式，跨屏移动后反复切回最近三个区域。即使输入间隔不规则，
// 只要图像仍在输出槽且版本一致，回拖不应再次派发。编辑后不可复用旧字。
{
  const grid=new api.Grid(10000,100,200,50)
  const cache=new FrameCache(api,{...options,dpr:1})
  const jobs=[],layers=[]
  const canvas={style:{},width:1101,height:579,before(el){layers.push(el)},transferControlToOffscreen(){}}
  const worker={postMessage(job){jobs.push(job)},terminate(){}}
  const labels={}
  const instance=await startDisplay({...options,api,canvas,grid,cache,
    pipeline:{createWorker:async()=>worker},controls:{sync(){}},mobile:false,
    state:{progress:0},params:new URLSearchParams('present=direct'),$:id=>labels[id]??={},fail(e){throw e}})
  try{
    const points=[[0,0],[0,15000],[6000,15000]]
    instance.wake()
    let now=performance.now()+5
    function move(i,dt){
      grid.scroll_to(...points[i],canvas.width,canvas.height)
      now+=dt
      tick(now)
    }
    for(let i=0;i<3;i++){
      move(i,17)
      assert.equal(jobs[i].slot,i)
      worker.onmessage({data:{slot:i,cells:3}})
      move(i,17)
    }
    for(let i=0;i<90;i++){
      const target=[1,0,1,2,0,2][i%6]
      move(target,[16,34,17,51][i%4])
      assert.equal(layers[target].style.opacity,'1')
      assert.ok(cache.covers(...points[target],canvas.width,canvas.height))
    }
    assert.equal(jobs.length,3)
    assert.ok(Number(labels.reuse.textContent)>0)
    cache.update({type:'edit',row:0,col:0,text:'新值'})
    move(0,17)
    assert.equal(jobs.length,4)
    assert.equal(jobs[3].changes.length,1)
    console.log('PC 横纵不规则回拖 90 次，初始绘制 3 次，回拖额外绘制 0 次，编辑后缓存失效通过')
  }finally{instance.stop();grid.free()}
}

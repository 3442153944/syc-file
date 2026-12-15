// 使用单文件页面中的真实 WASM 过渡和缓存逻辑。每组三次短移动，随后短暂停顿。
// 交替时间间隔模拟手部微停。后台延迟取 8 ms，统计缺少有效画面的移动采样。
import {readFileSync} from 'node:fs'
import assert from 'node:assert/strict'
const html=readFileSync(new URL('../target/yl-table.html',import.meta.url),'utf8')
const [,bindings,src]=[...html.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)].map(m=>m[1])
const api=await import(bindings)
await api.default({module_or_path:html.match(/fetch\('(data:application\/wasm;base64,[^']+)'/)[1]})
const {FrameCache}=await import(src)
const options={width:1155,height:560,rows:10000,cols:100,w:165,h:40,padX:330,padY:400}
function replay(axis,hz,step){
  const cache=new FrameCache(api,options),motion=new api.ScrollMotion()
  motion.set_scale(options.cols*options.w/options.width,options.rows*options.h/options.height)
  const selection=[0,0,0,0]
  let x=0,y=0,goal=0,next=0,last=0,speed=0,jumps=0,misses=0,jobs=0,moves=0,index=0
  const intervals=[16,16,46,16,16,63,16,16,78,16,16,32]
  cache.request({x,y,selection,progress:0,now:0})
  cache.complete({},0,0)
  for(let i=0;i<=hz*4.3;i++){
    const now=i*1000/hz
    if(cache.job) cache.complete({ms:8},x,y,options)
    while(next<=now&&next<4000){
      goal+=step
      motion.target(x,y,axis==='x'?goal:0,axis==='y'?goal:0,next,96)
      next+=intervals[index++%intervals.length]
    }
    const sampling=motion.active()
    if(sampling) [x,y]=motion.sample(now)
    const pos=x+y
    const delta=pos-last
    assert.ok(delta>=0 && pos<=goal)
    if(delta>0){
      moves++
      if(!cache.covers(x,y,options.width,options.height)) misses++
    }
    jumps+=Math.abs(delta-speed)
    last=pos
    speed=delta
    const seek=sampling&&!cache.covers(x,y,options.width,options.height)
    if(cache.request({x,y,selection,progress:0,now:seek?undefined:now,seek,
        target:sampling?[axis==='x'?goal:0,axis==='y'?goal:0]:null})) jobs++
  }
  assert.equal(last,goal)
  assert.equal(motion.active(),false)
  assert.ok(cache.covers(x,y,options.width,options.height))
  // 小步拖动应完全由现有缓存衔接。大步拖动允许部分采样等待新纹理。
  assert.ok(misses <= (step===800 ? moves*0.1 : 0))
  assert.ok(jumps/moves < (hz===60 ? {18:2,120:14,800:90} : {18:0.8,120:5,800:30})[step])
  console.log({axis,hz,step,jobs,moves,misses,meanDeltaChange:(jumps/moves).toFixed(2)})
  cache.queue.free()
  motion.free()
}
for(const hz of [60,120]){
  replay('x',hz,18)
  replay('y',hz,120)
  replay('y',hz,800)
}

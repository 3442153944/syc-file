// 加载最终交付的 HTML 内嵌模块，用模拟浏览器事件检查 JS 与真实 WASM 的坐标、
// 键盘和剪贴板约定。测试不访问系统剪贴板，真实触控和输入法仍需在设备上验收。
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
const html=readFileSync(new URL('../target/yl-table.html',import.meta.url),'utf8')
const code=html.split('<script type="module">')[1].split('</script>')[0]
const [inputURL,wasmURL]=[...code.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)].map(m=>m[1])
const binary=code.match(/fetch\('(data:application\/wasm;base64,[^']+)'/)[1]
const {attachInput}=await import(inputURL)
const {default:init,Grid,ScrollMotion}=await import(wasmURL)
await init({module_or_path:binary})
const grid=new Grid(10000,100,200,50)
const elements={}
const $=key=>elements[key]??={
  style:{setProperty(k,v){this[k]=v}},classList:{add(){},remove(){},toggle(){}},focus(){},setSelectionRange(start,end){this.selectionStart=start;this.selectionEnd=end},setPointerCapture(){},
  addEventListener(event,handler){this['on'+event]=handler},
  scrollTo(x,y){this.scrollLeft=x;this.scrollTop=y;this.onscroll()},
  scrollBy(x,y){this.scrollTo(this.scrollLeft+x,this.scrollTop+y)}
}
const canvas=$('table'),sheet=$('sheet'),editor=$('editor')
Object.assign(sheet,{scrollLeft:0,scrollTop:0,clientWidth:600,clientHeight:300})
Object.assign(canvas,{width:1200,height:600,getBoundingClientRect:()=>({left:0,top:0,right:600,bottom:300})})
globalThis.window=$('window')
globalThis.ResizeObserver=class{observe(){}}
globalThis.cancelAnimationFrame=()=>{}
const state={progress:0}
const controls=attachInput({$,canvas,sheet,stage:$('stage'),grid,state,rows:10000,cols:100,w:200,h:50,invalidate(){}})
const event={isPrimary:true,pointerId:1,pointerType:'mouse',button:0,preventDefault(){}}
function pointer(type,x,y,button=0){
  canvas['onpointer'+type]({...event,button,type:'pointer'+type,clientX:x,clientY:y})
}
function key(key){editor.onkeydown({...event,key})}
sheet.onwheel({...event,shiftKey:true,deltaY:100})
assert.equal(sheet.scrollLeft,100)
pointer('down',220,70,1)
pointer('move',120,20,1)
pointer('up',120,20,1)
assert.deepEqual([sheet.scrollLeft,sheet.scrollTop],[200,50])
pointer('down',12,9)
pointer('move',112,34)
pointer('up',112,34)
assert.deepEqual([...grid.selection()],[2,2,3,3])
let text=''
const clip={...event,clipboardData:{types:['text/plain'],getData:()=>text,setData:(_,s)=>{text=s}}}
editor.oncopy(clip)
assert.equal(text,'24 MB\t已完成\n36 MB\t已完成')
text='中文\tABC\r\n123\t最后一格\r\n'
editor.onpaste(clip)
assert.equal(grid.edited(3,3),'最后一格')
key('F2')
const range=()=>[editor.selectionStart,editor.selectionEnd]
assert.deepEqual(range(),[4,4])
// 浏览器先定位光标、再选词。双击应扩展到分隔符边界，单击保持原位置。
editor.setSelectionRange(2,2)
editor.onclick({...event,detail:1})
controls.sync()
assert.deepEqual(range(),[2,2])
editor.setSelectionRange(0,2)
editor.onclick({...event,detail:2})
assert.deepEqual(range(),[0,4])
function doubleClick(value,caret,start,end,expected){
  editor.value=value
  editor.setSelectionRange(caret,caret)
  editor.onclick({...event,detail:1})
  editor.setSelectionRange(start,end)
  editor.onclick({...event,detail:2})
  assert.equal(editor.value.slice(...range()),expected)
}
doubleClick('海南项目ABC2026同步',4,2,4,'海南项目ABC2026同步')
doubleClick('任务，海南项目同步。完成',6,5,7,'海南项目同步')
doubleClick('项目名称 文件编号',4,2,5,'项目名称')
doubleClick('a_bcd',3,0,5,'bcd')
doubleClick('任务📁同步-01',5,4,5,'同步')
doubleClick('任务，结束',2,2,3,'，')
doubleClick('2026-12-14',9,8,10,'14')
editor.onclick({...event,detail:3})
assert.deepEqual(range(),[0,editor.value.length])
key('Escape')
key('Enter')
assert.deepEqual(range(),[4,4])
editor.value='取消'
key('Escape')
assert.equal(grid.edited(3,3),'最后一格')
editor.oncompositionstart()
editor.value='输入测试'
key('Enter')
assert.equal(grid.edited(3,3),'最后一格')
editor.oncompositionend()
sheet.scrollTo(600,800)
key('Enter')
assert.equal(grid.edited(3,3),'输入测试')
sheet.scrollTo(0,0)
controls.sync()
assert.equal(grid.demo_copy(0),'输入测试')
key('ArrowRight')
assert.deepEqual([...grid.selection()],[3,4,3,4])
console.log('交互测试通过：横向滚动、拖动、框选、复制粘贴、取消、组合输入、编辑中滚动和键盘导航。')

// 一轮显示回调内合并多次鼠标移动。松开时即使没有后续 scroll 事件也不能丢失最后位置。
sheet.scrollTo(0,0)
let writes=0
const scroll=sheet.scrollTo.bind(sheet)
sheet.scrollTo=(x,y)=>{writes++;scroll(x,y)}
pointer('down',420,260,1)
for(const [x,y] of [[400,249],[250,247],[362,180],[215,211]]) pointer('move',x,y,1)
assert.equal(writes,0)
controls.sync()
assert.equal(writes,1)
assert.deepEqual([...grid.position(0,0)],[-410,-98])
pointer('move',310,130,1)
pointer('up',300,125,1)
assert.equal(writes,2)
assert.deepEqual([...grid.position(0,0)],[-240,-270])
console.log('PC 不规则平移合并和松开位置检查通过')

// 使用打包后的真实 Rust 平滑器模拟原生滑块突跳。鼠标抬起后没有新的 scroll 事件，
// 仍应按时间推进；改用滚轮后应直接跟随原生位置。
{
  const motion=new ScrollMotion()
  const grid=new Grid(10000,100,200,50)
  const scroller=$('scrollTest')
  Object.assign(scroller,{scrollLeft:0,scrollTop:0,clientWidth:600,clientHeight:300})
  $('smooth').value='96'
  let immediate=0
  const controls=attachInput({$,canvas,sheet:scroller,stage:$('stage'),grid,state,
    rows:10000,cols:100,w:200,h:50,motion,onSeek(){immediate++},invalidate(){}})
  scroller.scrollTo(100,400)
  const start=performance.now()
  controls.sync(start+32)
  const [x,y]=grid.position(0,0)
  assert.ok(x<0 && x>-200 && y<0 && y>-800)
  controls.sync(start+110)
  assert.deepEqual([...grid.position(0,0)],[-200,-800])
  assert.equal(motion.active(),false)
  assert.equal(immediate,0)
  $('smooth').value='0'
  scroller.scrollTo(200,1000)
  assert.equal(immediate,1)
  assert.deepEqual([...grid.position(0,0)],[-400,-2000])
  $('smooth').value='96'
  scroller.onwheel({...event,deltaX:0,deltaY:6})
  scroller.scrollTo(200,1006)
  controls.sync()
  assert.equal(motion.active(),false)
  assert.deepEqual([...grid.position(0,0)],[-400,-2012])
  motion.free()
  grid.free()
  console.log('原生滑块平滑、最终落点、关闭过渡与滚轮直通通过')
}

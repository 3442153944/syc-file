// 直接执行离线页面的启动模块，模拟浏览器输入、独立子表及无 WebGPU 的 Worker。
// Canvas 记录绘制指令，用于核对数据流，不替代浏览器或设备上的像素验收。
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
const html=readFileSync(new URL('../target/yl-form.html',import.meta.url),'utf8')
const code=html.split('<script type="module">')[1].split('</script>')[0]
const labels=[],frames=[],changes=[],workers=[]
const ctx=new Proxy({measureText:v=>({width:v.length*8}),fillText:v=>labels.push(v),
  createLinearGradient:()=>({addColorStop(){}})}, {get:(a,k)=>a[k]??(()=>{})})
function node(){
  return {
    style:{setProperty(){}},classList:{add(){},remove(){},toggle(){}},dataset:{},
    clientWidth:600,clientHeight:360,scrollLeft:0,scrollTop:0,width:600,height:360,
    value:'',textContent:'',add(){},append(){},remove(){},before(){},focus(){},setSelectionRange(){},
    replaceWith(){},cloneNode:node,attachShadow:root,getContext:()=>ctx,
    getBoundingClientRect:()=>({x:0,y:0,left:0,top:0,width:600,height:360}),
    addEventListener(type,fn){this['listen'+type]=fn},removeEventListener(){},
    scrollTo(x,y){this.scrollLeft=x;this.scrollTop=y}
  }
}
function root(){
  let nodes={}
  return {...node(),documentElement:{dataset:{form:'1'}},createElement:node,querySelector:()=>({...node(),replaceWith(){nodes={}}}),
    getElementById:id=>nodes[id]??=node()}
}
globalThis.document=root()
globalThis.window={...node(),navigator:{},devicePixelRatio:1}
globalThis.location={search:''}
globalThis.Option=class{}
globalThis.ResizeObserver=class{observe(){}disconnect(){}}
globalThis.requestAnimationFrame=fn=>frames.push(fn)
globalThis.cancelAnimationFrame=()=>{}
globalThis.OffscreenCanvas=class{constructor(width,height){Object.assign(this,{width,height})}getContext(){return ctx}transferToImageBitmap(){return {close(){}}}}
globalThis.Worker=class{
  constructor(url){this.code=fetch(url).then(r=>r.text())}
  async postMessage(msg){
    if(msg.init){
      workers.push(msg)
      this.scope={navigator:{},postMessage:data=>this.onmessage({data})}
      Function('self',await this.code)(this.scope)
    }
    await this.scope.onmessage({data:msg})
  }
  terminate(){}
}
const columns=[{prop:'id',label:'编号'},{prop:'v',label:'数量',unit:'件',editProps:{as:'input-number'}}]
const data=[{id:1,v:20,__editable:true},{id:2,v:3,__editable:true}]
let resolveLink
globalThis.ylTableOptions={data,columns,features:{mediaPaste:true},
  onMediaPaste:()=>new Promise(resolve=>resolveLink=resolve),summary:{side:'bottom',fields:['v']},
  onDataChange:(rows,change)=>changes.push({rows,change}),
  subtables:[{id:'child',parentKey:1,expanded:true,columns,data,summary:{side:'top',unit:'',values:{columns:{v:'子表总额'}}}}]}
const $=document.getElementById
const wait=()=>new Promise(r=>setTimeout(r,25))
await import('data:text/javascript;base64,'+Buffer.from(code).toString('base64'))
assert.ok(globalThis.ylTable,$('status').textContent)
const table=globalThis.ylTable
assert.ok(workers[0]?.cpu,$('status').textContent)
frames.shift()(performance.now()+20)
await wait()
assert.ok(labels.includes('23 件'))
assert.ok(labels.includes('件'))
assert.ok(labels.includes('数量'))
assert.ok(table.child('child')?.model)
const child=table.child('child')
for(const tick of frames.splice(0))tick(performance.now()+45)
assert.ok(labels.includes('子表总额'))
const supplied={columns:{v:'1,234.00'},rows:{1:'订单甲',2:'订单乙'}}
table.setSummaryValues(supplied)
assert.equal(labels.at(-1),'1,234.00 件')
assert.equal(changes.length,0)
assert.throws(()=>table.setSummaryValues({columns:{v:NaN}}),TypeError)
supplied.columns.v='不应生效'
child.grid.select(1,1,false)
child.execute('clear')
await wait()
assert.equal(child.model.text(0,1),'')
assert.equal(table.model.text(0,1),'20')
child.undo()
await wait()
assert.equal(child.model.text(0,1),'20')
for(const edge of ['left','right','top','bottom']){
  $('totalSide').value=edge
  $('totalSide').onchange()
  assert.equal($('frame').dataset.side,edge)
  if(edge==='left'||edge==='right')assert.deepEqual(labels.slice(-2),['订单甲','订单乙'])
  else assert.equal(labels.at(-1),'1,234.00 件')
}
const {grid,model}=table
grid.select(1,1,false)
$('editor').onpaste({preventDefault(){},clipboardData:{files:[{}]}})
await wait()
$('sortAsc').onclick()
resolveLink('99')
await wait()
assert.equal(grid.selection()[2],2)
assert.equal(changes.at(-1).rows[0].v,3)
assert.equal(model.text(1,1),'20')
$('totalSide').value='right'
$('totalSide').onchange()
assert.deepEqual(labels.slice(-2),['订单乙','订单甲'])
grid.select(1,1,false);grid.select(2,1,true)
table.execute('clear')
await wait()
assert.deepEqual(changes.at(-1).rows.map(v=>v.v),[null,null])
assert.deepEqual(labels.slice(-2),['订单乙','订单甲'])
table.undo()
await wait()
assert.deepEqual(changes.at(-1).rows.map(v=>v.v),[3,20])
table.redo()
await wait()
assert.equal(model.text(0,1),'')
table.undo()
await wait()
table.subtables.collapseAll()
grid.select(1,0,false);grid.select(1,1,true)
table.execute('merge')
await wait()
assert.deepEqual([...grid.root_cell(1,1)],[1,0])
table.execute('split')
await wait()
assert.deepEqual([...grid.root_cell(1,1)],[1,1])
table.execute('addRow')
await wait()
assert.equal(model.row_count(),3)
globalThis.ylTable.execute('addColumn')
await wait()
assert.equal(model.column_count(),3)
globalThis.ylTable.undo()
await wait()
assert.equal(model.column_count(),2)
globalThis.ylTable.undo()
await wait()
assert.equal(model.row_count(),2)
$('zoomIn').onclick()
await new Promise(r=>setTimeout(r,220))
assert.equal(globalThis.ylTable.grid.cell_box(1,0)[3],44)
assert.equal(model.text(0,1),'3')
console.log('离线模块启动、无 WebGPU 工作线程、合计、主子表实例、选区清空、排序、合并拆分、结构撤销和缩放通过')
const current=globalThis.ylTable
assert.equal(current,table)
$('totalSide').value='bottom'
$('totalSide').onchange()
assert.equal(labels.at(-1),'1,234.00 件')
current.setSummaryValues({columns:{v:0}})
assert.equal(labels.at(-1),'0 件')
current.setSummaryValues({columns:{}})
assert.equal(labels.at(-1),'')
current.setSummaryValues(null)
assert.equal(labels.at(-1),'23 件')
console.log('外部行列合计、主键排序、主子表隔离、缩放保留和恢复内部求和通过')
current.setEditable(0,false)
await wait()
assert.equal(model.editable(0,1),false)
current.undo()
await wait()
assert.equal(model.editable(0,1),true)
for(const flag of ['clear','merge','addRow','addColumn','paste'])globalThis.ylTableOptions.features[flag]=false
current.grid.select(1,0,false);current.grid.select(1,1,true)
for(const type of ['clear','merge','addRow','addColumn'])current.execute(type)
$('editor').onpaste({preventDefault(){},clipboardData:{types:['text/plain'],getData:()=> '123'}})
assert.equal(model.row_count(),2)
assert.equal(model.column_count(),2)
assert.deepEqual([...current.grid.root_cell(1,1)],[1,1])
assert.equal(model.text(0,1),'3')
const raw=new (await import([...code.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)][1][1])).GridHistory(100)
raw.record(current.grid,'{}')
current.grid.edit(1,1,'"含引号"')
current.grid.select(1,1,false)
const text=current.grid.demo_copy(0)
current.grid.paste(text)
assert.equal(current.grid.edited(1,1),'"含引号"')
raw.record(current.grid,'{}')
raw.restore(current.grid,false)
assert.equal(current.grid.edited(1,1),'3')
assert.deepEqual([...current.grid.tab_target(false)],[2,0])
console.log('四边合计、子表独立撤销、附件迟到拦截、功能关闭、普通网格历史、引号往返与 Tab 换行通过')
globalThis.ylTableOptions.summary.units={v:'箱'}
current.setSummaryValues({columns:{v:6}})
assert.equal(labels.at(-1),'6 箱')
globalThis.ylTableOptions.summary.unit=({side})=>side==='right'?'元':''
$('totalSide').value='right'
$('totalSide').onchange()
current.setSummaryValues({rows:{1:25,2:0}})
assert.deepEqual(labels.slice(-2),['0 元','25 元'])
console.log('数值和单位分离、零值显示、列单位继承、子表关闭继承、四边合计覆盖通过')

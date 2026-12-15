// 从独立页面加载发布版本，覆盖宿主回调、输入端网格和绘制端网格之间的状态传递。
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
const html=readFileSync(new URL('../target/yl-layout.html',import.meta.url),'utf8')
const [,bindings,pipe,,,,tools,details]=[...html.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)].map(m=>m[1])
const api=await import(bindings)
await api.default({module_or_path:html.match(/fetch\('(data:application\/wasm;base64,[^']+)'/)[1]})
const {attachTools,wrapRules}=await import(tools)
const {placeDetail,attachDetails}=await import(details)
const {applyChanges}=await import(pipe)
const model=api.demo_form(),grid=new api.Grid(101,11,120,40),worker=new api.Grid(101,11,120,40)
const geometry={json:'{}'},state={progress:0}
for(const g of [grid,worker]){model.populate(g);g.scroll_to(0,0,480,280)}
const nodes={},$=id=>nodes[id]??={style:{},addEventListener(name,cb){this[name]=cb}}
$('styleScope').value='cell'
const change=e=>{rules.invalidate(e);applyChanges(worker,[e])}
let count=0
const rules=wrapRules({model,grid,cols:11,geometry,state,change,callback:({prop,record,value,row})=>{
  count++
  if(prop==='name'&&row&&record.qty===2)return value.length>2
},report:assert.fail})
const sync=()=>rules.sync(480,280)
sync()
assert.equal(count,28)
assert.ok(grid.cell_wrap(1,1)&&worker.cell_wrap(1,1))
sync()
assert.equal(count,28)
model.edit(0,2,'3')
change({type:'edit',row:1,col:2,text:'3'})
sync()
assert.equal(count,32)
assert.equal(worker.cell_wrap(1,1),false)
const controls={commit(){},editing(){return false},sync,redraw(){},configure(config){
  geometry.json=JSON.stringify(config)
  grid.set_layout(geometry.json,1)
  change({type:'layout',layout:geometry.json,dpr:1})
  sync()
}}
const options={}
const form={close(){},describe(){},review:{afterSort(){}}}
const menu=attachTools({$,model,grid,geometry,controls,change,form,options,details:{close(){}}})
grid.select(4,1,false)
function choose(name,value){$(name).value=value;$(name).onchange()}
choose('styleScope','table')
choose('lineMode','wrap')
choose('styleScope','column')
choose('lineMode','ellipsis')
choose('styleScope','cell')
choose('lineMode','wrap')
choose('horizontal','center')
choose('vertical','bottom')
assert.deepEqual([...worker.cell_alignment(4,1)],[1,2])
assert.equal(worker.cell_wrap(4,1),true)
assert.equal(worker.cell_wrap(5,1),false)
assert.equal(worker.cell_wrap(4,2),true)
$('clearFormat').onclick()
assert.equal(worker.cell_wrap(4,1),false)
// 返回较晚的旧排序结果、重复主键或执行期间发生编辑均不得覆盖新数据。
let release
options.onSort=({rows,order,prop})=>{
  assert.equal(prop,'id')
  return order==='asc'?new Promise(resolve=>{release=()=>resolve(rows)}):{rows:rows.reverse()}
}
const old=menu.sort(0,'asc')
await menu.sort(0,'desc')
release()
await old
assert.equal(worker.edited(1,0),'100')
assert.equal(model.editable(97,2),false)
assert.equal(model.editable(99,2),true)
const before=model.data_json()
options.onSort=({rows})=>{rows[0]=rows[1];return rows}
await menu.sort(0,'asc')
assert.equal(model.data_json(),before)
assert.match($('sortStatus').textContent,/行键/)
options.onSort=({rows})=>{model.edit(99,2,'7');return rows}
await menu.sort(0,'asc')
assert.equal(model.text(99,2),'7')
assert.match($('sortStatus').textContent,/有变化/)
const anchor={l:310,t:190,r:430,b:230},focus={l:220,t:80,r:340,b:125}
const fit=placeDetail(anchor,focus,360,240,440,240)
assert.ok(fit&&fit.x+fit.w<=432&&fit.y+fit.h<=232)
for(const a of [anchor,focus])assert.ok(fit.x>=a.r||fit.x+fit.w<=a.l||fit.y>=a.b||fit.y+fit.h<=a.t)
globalThis.window=$('window')
globalThis.innerWidth=800
globalThis.innerHeight=600
const canvas=$('canvas'),tip=$('cellDetail')
canvas.getBoundingClientRect=()=>({left:0,top:0})
$('formPanel').hidden=true
Object.assign(tip,{offsetWidth:180,offsetHeight:90,hidden:true})
const detail=attachDetails({$,grid,canvas,sheet:$('sheet'),cols:11,dpr:1,state,options:{delay:0,maxWidth:180,maxHeight:90}})
detail.frame([2,1])
canvas.pointermove({clientX:135,clientY:85})
await new Promise(done=>setTimeout(done,5))
assert.equal(tip.hidden,false)
assert.equal(tip.textContent,grid.edited(2,1))
assert.equal(tip.style.maxHeight,'90px')
$('sheet').scroll()
assert.ok(tip.hidden)
$('detailWidth').valueAsNumber=144
$('detailHeight').valueAsNumber=62
$('detailWidth').onchange()
assert.equal($('detailHeight').value,62)
console.log('三级样式、动态换行缓存与重算、异步排序回写、主键校验、编辑冲突、气泡定位和滚动关闭通过')

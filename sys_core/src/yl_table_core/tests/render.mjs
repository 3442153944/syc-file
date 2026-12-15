// 使用独立页面中的真实 WASM 网格，验证逻辑行列、绘制线程和点击回调采用一致的坐标。
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
const html=readFileSync(new URL('../target/yl-layout.html',import.meta.url),'utf8')
const [input,bindings,pipe,,,,,,renderURL,subURL]=[...html.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)].map(m=>m[1])
const api=await import(bindings)
await api.default({module_or_path:html.match(/fetch\('(data:application\/wasm;base64,[^']+)'/)[1]})
const {createRender,renderSample}=await import(renderURL)
const {attachInput}=await import(input)
const {applyChanges}=await import(pipe)
const grid=new api.Grid(101,11,120,40),worker=new api.Grid(101,11,120,40),model=api.demo_form()
const elements={},$=id=>elements[id]??={style:{setProperty(){}},classList:{add(){},remove(){},toggle(){}},
  addEventListener(){},setPointerCapture(){},focus(){},setSelectionRange(){}}
globalThis.window=$('window')
globalThis.cancelAnimationFrame=()=>{}
globalThis.ResizeObserver=class{observe(){}}
globalThis.Image=class{naturalWidth=32;naturalHeight=16;async decode(){}}
globalThis.document={createElement(){return {getContext:()=>({clearRect(){},drawImage(){},getImageData:()=>({data:new Uint8Array(256*256*4)})})}}}
const canvas=$('table'),sheet=$('sheet')
Object.assign(canvas,{width:480,height:240,getBoundingClientRect:()=>({left:0,top:0,right:480,bottom:240})})
Object.assign(sheet,{clientWidth:480,clientHeight:240,scrollTop:0,scrollLeft:0,scrollTo(x,y){this.scrollLeft=x;this.scrollTop=y}})
const state={progress:0}
model.populate(grid)
model.populate(worker)
const args={$,canvas,sheet,stage:$('stage'),grid,model,rows:101,cols:11,w:120,h:40,state,invalidate(){}}
const geometry={json:'{}'}
const controls=attachInput({...args,geometry,onChange:e=>applyChanges(worker,[e])})
const clicks=[],patches=[]
let mode='gradient'
const config=renderSample(msg=>clicks.push(msg),()=>mode)
const change=e=>{patches.push(JSON.parse(e.json));applyChanges(worker,[e])}
const render=controls.render=await createRender({...args,config,change,report:assert.fail,redraw(){}})
assert.deepEqual([...render.images.ratios],[2,2,2])
render.restore()
render.sync(480,240)
assert.equal(patches[0].cells.find(([r,c])=>r===1&&c===0)[2].image,2)
assert.equal(patches[0].cells.find(([r,c])=>r===1&&c===3)[2].tag,'#fee2e2')
assert.equal(patches[0].rows[1].background.from,'#e1f7ef')
assert.equal(patches[0].columns[0].color,'#426281')
render.sync(480,240)
assert.equal(patches.length,1)
const point=(type,x,y)=>canvas['onpointer'+type]({type:'pointer'+type,isPrimary:true,button:0,pointerId:1,
  clientX:x,clientY:y,pointerType:'mouse',preventDefault(){}})
point('down',20,60)
point('up',20,60)
assert.equal(clicks.length,1)
assert.match(clicks[0],/图片点击/)
point('down',140,60)
point('up',140,60)
assert.deepEqual(clicks.slice(1),['单元格 1 / 1','列 · 任务名称','行 · 1','背景'])
point('down',140,60)
point('move',280,100)
point('up',280,100)
assert.equal(clicks.length,5)
sheet.scrollTop=400
controls.sync()
render.sync(480,240)
point('down',140,60)
point('up',140,60)
assert.equal(clicks.at(-2),'行 · 11')
mode='image'
render.refresh()
render.sync(480,240)
assert.equal(patches.at(-1).table.background.image,3)
config.renderCell=({row,col})=>row===11&&col===1?{text:'标签',tag:'#aaaaaa'}:null
render.refresh()
render.sync(480,240)
assert.equal(patches.at(-1).cells[0][2].text,'标签')
assert.equal(worker.edited(11,1),'同步任务 11')
assert.equal(render.displayText(11,1),'标签')
config.renderCell=()=>null
render.invalidate({type:'edit',row:11})
render.sync(480,240)
assert.equal(patches.at(-1).cells[0][2].text,undefined)
console.log('自定义图层、图片注册、行列样式、点击顺序与中止、框选排除、滚动定位和刷新通过')

// 行下和格内子表走同一套回调、图片和控件计划，点击不得改动父表的活动格。
const {attachSubtables,subtableSample}=await import(subURL)
sheet.scrollTop=0
controls.sync()
const specs=subtableSample(msg=>clicks.push(msg))
specs[0].parentKey=1
const events=[]
const nested=controls.subtables=attachSubtables({specs,onExpandChange:keys=>events.push(keys),controls,model,render,geometry,canvas,dpr:1,grid,report:assert.fail})
worker.scroll_to(0,0,480,240)
assert.deepEqual(grid.extent(),worker.extent())
assert.deepEqual([...grid.subtable_hit(425,127)],[0,1,3])
assert.deepEqual(grid.subtable_hit(425,127),worker.subtable_hit(425,127))
const layout=JSON.parse(geometry.json)
assert.equal(layout.subtables[0].render.cells.find(([r,c])=>r===2&&c===1)[2].progress,0.56)
const selected=[...grid.selection()]
assert.deepEqual([...grid.expansion_hit(20,60)],[1,1])
assert.equal(grid.cell_box(1,0)[0],40)
point('down',20,60)
point('up',20,60)
assert.ok(!nested.expanded('files'))
assert.deepEqual(events.at(-1),['summary'])
point('move',20,60)
assert.equal(canvas.style.cursor,grid.cursor_style('action'))
canvas.onpointerleave()
point('down',20,60)
point('up',20,60)
assert.ok(nested.expanded('files'))
canvas.ondblclick({clientX:20,clientY:60})
assert.ok(!controls.editing())
assert.deepEqual([...grid.selection()],selected)
point('down',425,127)
point('up',425,127)
assert.match(clicks.at(-1),/项目资料/)
point('down',200,220)
point('up',200,220)
assert.match(clicks.at(-1),/格内子表/)
assert.deepEqual([...grid.selection()],selected)
assert.ok(grid.is_taken_over(2,1))
controls.select(2,1)
controls.begin(true)
assert.ok(!controls.editing())
assert.ok(nested.toggle('files',false))
sheet.scrollTop=0
controls.sync()
assert.equal(grid.cell_box(2,1)[1],80)
assert.ok(nested.toggle('summary',false))
assert.equal(grid.cell_box(2,1)[3],40)
assert.equal(grid.extent()[1],4040)
assert.ok(!grid.is_taken_over(2,1))
nested.expandAll()
assert.ok(grid.is_taken_over(2,1))
nested.collapseAll()
assert.ok(!grid.is_taken_over(2,1))
nested.toggle('files',true)
model.apply_sorted_rows(grid,JSON.stringify(JSON.parse(model.data_json()).reverse()),'id')
nested.invalidate({type:'edit'})
nested.sync()
assert.equal(JSON.parse(geometry.json).subtables[0].row,100)
config.rows={1:{takeover:true}}
config.columns={2:{type:'link'}}
config.cells={'1,2':{takeover:false},'3,3':{type:'button',text:'查看'}}
render.refresh()
render.sync(480,240)
assert.ok(worker.is_taken_over(1,1))
assert.ok(!worker.is_taken_over(1,2))
assert.ok(worker.is_taken_over(2,2))
assert.ok(worker.is_taken_over(3,3))
console.log('子表控件计划、两种挂载、滚动坐标、点击隔离、还原、行键排序与三级接管通过')

// 用页面的真实多级表头、合并规则和固定列复测，避免只验证等宽的空布局。
const layoutURL=[...html.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)][5][1]
const {tableLayout}=await import(layoutURL)
const sample=await tableLayout(sheet,{upSvg:null,downSvg:null},true)
assert.ok(controls.configure(JSON.parse(sample.json)))
sheet.scrollTop=0
controls.sync()
const regular=subtableSample(assert.fail)
for(const item of regular)delete item.expanded
const compact=controls.subtables=attachSubtables({specs:regular,controls,model,render,geometry,canvas,dpr:1,grid,report:assert.fail})
assert.equal(JSON.parse(geometry.json).subtables.length,0)
const top=grid.cell_box(1,0)[1]
assert.deepEqual([...grid.expansion_hit(20,top+15)],[1,1])
assert.ok(compact.expandAll())
assert.equal(grid.cell_box(2,1)[1],top+54+96)
assert.equal(grid.cell_box(2,1)[0],40+94)
assert.ok(compact.collapseAll())
assert.equal(grid.cell_box(2,1)[1],top+54)
console.log('多级表头下默认收起、整表展开与还原通过')

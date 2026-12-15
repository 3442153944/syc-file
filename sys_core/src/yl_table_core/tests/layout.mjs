// 从独立布局页加载实际模块，验证主线程、离屏网格和按像素调度的缓存使用同一套坐标。
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
const html=readFileSync(new URL('../target/yl-layout.html',import.meta.url),'utf8')
assert.match(html,/data-layout="1"/)
const [inputURL,bindings,pipe,,,layout]=[...html.matchAll(/'(data:text\/javascript;base64,[^']+)'/g)].map(m=>m[1])
const api=await import(bindings)
await api.default({module_or_path:html.match(/fetch\('(data:application\/wasm;base64,[^']+)'/)[1]})
const {tableLayout}=await import(layout)
const {attachInput}=await import(inputURL)
const {FrameCache,applyChanges}=await import(pipe)
const elements={}
const $=id=>elements[id]??={style:{setProperty(k,v){this[k]=v}},classList:{add(){},remove(){},toggle(){}},
  addEventListener(k,fn){this['on'+k]=fn},focus(){},setSelectionRange(start,end){this.selectionStart=start;this.selectionEnd=end}}
globalThis.ResizeObserver=class{observe(){}}
globalThis.window=$('window')
const sheet=$('sheet'),canvas=$('table'),editor=$('editor')
Object.assign(sheet,{clientWidth:521,clientHeight:251,scrollLeft:0,scrollTop:0})
// 在无浏览器的测试环境注入已解码的像素，检查两个独立 SVG 的位序和透明区。
globalThis.Image=class{
  async decode(){this.svg=await (await fetch(this.src)).text()}
}
globalThis.document={createElement(){
  const data=new Uint8Array(32*32*4)
  return {getContext:()=>({
    drawImage(image){data[image.svg.includes('M2 11')?3:4095]=127},
    getImageData(){return {data}}
  })}
}}
const icons=JSON.parse((await tableLayout(sheet,{},true)).json).arrowAlpha
assert.equal(icons[0][0],127)
assert.equal(icons[1][992],127)
const custom=JSON.parse((await tableLayout(sheet,{upSvg:'M2 11',downSvg:'down'})).json).arrowAlpha
assert.equal(custom[1][1023],127)
const layoutConfig=await tableLayout(sheet,{upSvg:null,downSvg:null,width:'90%',height:251},true)
assert.equal(sheet.style.width,'90%')
assert.equal(sheet.style.height,'251px')
const model=api.demo_form()
for(const dpr of [1,1.25,2]){
  const w=Math.round(254*dpr),h=Math.round(40*dpr),rows=model.row_count()+1,cols=model.column_count()
  const main=new api.Grid(rows,cols,w,h),worker=new api.Grid(rows,cols,w,h)
  main.set_layout(layoutConfig.json,dpr)
  worker.set_layout(layoutConfig.json,dpr)
  model.populate(main)
  const edits=[]
  main.visit_edits((row,col,text)=>edits.push({type:'edit',row,col,text,control:main.control_kind(row,col)}))
  applyChanges(worker,edits)
  sheet.scrollTop=sheet.scrollLeft=0
  Object.assign(canvas,{setPointerCapture(){},getBoundingClientRect(){return {left:0,top:0}}})
  const controls=attachInput({$,canvas,sheet,geometry:{...layoutConfig},
    onChange(change){cache.update(change);applyChanges(worker,[change])},stage:$('stage'),grid:main,rows,cols,w,h,dpr,state:{progress:0},invalidate(){}})
  const {width,height}=canvas
  const cache=new FrameCache(api,{width,height,w,h,rows,cols,extent:main.extent(),padX:0,padY:0})
  for(const [sx,sy] of [[0,0],[151,173],[402,380],[613,1950]]){
    sheet.scrollLeft=sx
    sheet.scrollTop=sy
    controls.sync()
    const [x,y]=main.origin()
    const job=cache.request({x,y,selection:[1,1,1,1],progress:0})
    assert.deepEqual([job.x,job.y],[x,y])
    worker.paint_origin(job.x,job.y,width,height)
    for(const p of [[2,2],[150,114],[width-1,height-1]]){
      assert.deepEqual(worker.hit(...p),main.hit(...p))
    }
    assert.deepEqual([...main.hit(2,2)],[0,0])
    assert.ok(cache.complete({},x,y,canvas))
  }
  controls.select(4,0)
  assert.deepEqual([...main.selection()],[3,0,3,0])
  assert.equal(main.position(3,0)[0],0)
  editor.onkeydown({key:'ArrowDown',preventDefault(){}})
  assert.equal(main.selection()[2],5)
  assert.deepEqual([...main.root_cell(9,0)],[6,0])
  main.edit(8,10,'手动')
  assert.deepEqual([...main.root_cell(9,0)],[9,0])
  controls.select(3,2)
  controls.begin(true)
  assert.ok(parseFloat(editor.style.height)>47)
  assert.ok(parseFloat(editor.style.width)<136)
  assert.equal(editor.style.textAlign,'right')
  assert.deepEqual([...main.cell_alignment(3,1)],[1,0])
  assert.deepEqual([...main.cell_alignment(1,1)],[0,1])
  controls.cancel()
  sheet.scrollLeft=sheet.scrollTop=0
  controls.sync()
  const dispatch=(type,x,y)=>canvas['onpointer'+type]({type:'pointer'+type,clientX:x,clientY:y,
    button:0,isPrimary:true,pointerId:1,pointerType:'mouse',preventDefault(){}})
  const initial=[...main.extent()],selection=[...main.selection()]
  const widthOf=c=>main.cell_box(1,c)[2],heightOf=r=>main.cell_box(r,1)[3]
  const original=[widthOf(1),widthOf(2),heightOf(1),heightOf(2)]
  dispatch('move',304,75)
  assert.equal(canvas.style.cursor,'col-resize')
  dispatch('down',304,75)
  dispatch('move',344,75)
  controls.sync()
  assert.equal(widthOf(1),original[0]+Math.round(40*dpr))
  dispatch('up',364,75)
  assert.equal(widthOf(1),original[0]+Math.round(60*dpr))
  assert.equal(widthOf(2),original[1])
  assert.equal(parseFloat($('extent').style.width),Math.ceil((initial[0]+Math.round(60*dpr))/dpr))
  dispatch('move',35,156)
  assert.equal(canvas.style.cursor,'row-resize')
  dispatch('down',35,156)
  dispatch('up',35,176)
  assert.equal(heightOf(1),original[2]+Math.round(20*dpr))
  assert.equal(heightOf(2),original[3])
  assert.equal(parseFloat($('extent').style.height),Math.ceil((initial[1]+Math.round(20*dpr))/dpr))
  dispatch('down',140,32)
  dispatch('move',140,52)
  controls.sync()
  assert.equal(main.cell_box(0,0)[3],Math.round(32*dpr)*2+Math.round(38*dpr)+Math.round(20*dpr))
  dispatch('cancel',140,52)
  assert.equal(main.cell_box(0,0)[3],Math.round(32*dpr)*2+Math.round(38*dpr))
  assert.deepEqual([...main.selection()],selection)
  assert.deepEqual(main.extent(),worker.extent())
  assert.deepEqual(main.extent(),cache.extent)
  assert.equal(cache.changes.length,1)
  // 滚到三级表头中段，先拖叶子列，再拖二级分组的右边界。
  // 非整数缩放时从实际物理边界换算位置，不依赖配置宽度的舍入顺序。
  sheet.scrollLeft=740
  controls.sync()
  const group=(level,col)=>main.header_box(level,col)
  const parent=group(0,4)[2],child=group(1,4)[2],sibling=group(1,6)[2],other=group(0,8)[2]
  const a=widthOf(4),b=widthOf(5),c=widthOf(6)
  const step=Math.round(40*dpr)
  const edge=box=>(box[0]+box[2])/dpr
  const first=edge(main.cell_box(0,4))
  dispatch('down',first,80)
  dispatch('up',first+40,80)
  assert.equal(widthOf(4),a+step)
  assert.equal(widthOf(5),b)
  assert.equal(group(1,4)[2],child+step)
  assert.equal(group(0,4)[2],parent+step)
  const second=edge(group(1,4))
  dispatch('down',second,48)
  dispatch('up',second+20,48)
  assert.equal(widthOf(4),a+step)
  assert.equal(widthOf(5),b+Math.round(20*dpr))
  assert.equal(widthOf(6),c)
  assert.equal(group(1,4)[2],child+step+Math.round(20*dpr))
  assert.equal(group(0,4)[2],parent+step+Math.round(20*dpr))
  assert.equal(group(1,6)[2],sibling)
  assert.equal(group(0,8)[2],other)
  worker.paint_origin(...main.origin(),width,height)
  assert.deepEqual(worker.header_box(0,4),group(0,4))
  assert.deepEqual(worker.header_box(1,4),group(1,4))
  cache.queue.free()
  main.free()
  worker.free()
}
model.free()
console.log('变尺寸布局、跨分区命中、合并导航、吸附原点、三组缩放比例、编辑定位、子列和父级联动、表头拖动取消和行列独立调节通过')

// 宿主转发键盘和手势。变更以一次同步提交为边界，粘贴或排序产生的多个格子只通知一次。
export function attachActions({$,api,session,options,model,controls,form,grid,geometry,sheet,canvas,signal,restart,dpr,zoom}){
  const f=options.features??{}
  const enabled=name=>f[name]!==false
  const notify=message=>{$('notice').textContent=String(message)}
  const editor=$('editor')
  const History=model?api.TableHistory:api.GridHistory
  const limit=Math.max(0,Math.floor(options.historyLimit??100))
  const history=enabled('history')&&limit?(session.history??=new History(limit)):null
  function record(){
    if(model)history?.record(model,grid,layout())
    else history?.record(grid,layout())
  }
  let queued=false,reason='edit'
  const layout=()=>{
    const {subtables,expandRows,arrowAlpha,...value}=JSON.parse(geometry.json)
    return JSON.stringify(value)
  }
  function updateButtons(){
    $('undo').disabled=!history?.can_undo()
    $('redo').disabled=!history?.can_redo()
  }
  function save(){
    if(!queued||signal.aborted)return
    queued=false
    record()
    updateButtons()
    totals.invalidate()
    const type=reason
    reason='edit'
    if(options.onDataChange&&model){
      const data=JSON.parse(model.data_json())
      try{options.onDataChange(data,{type,columns:JSON.parse(model.columns_json()),layout:JSON.parse(layout())})}
      catch(e){notify(e)}
    }
  }
  function changed(type='edit'){
    if(type!=='edit')reason=type
    if(!queued){queued=true;queueMicrotask(save)}
  }
  function restore(redo){
    if(!history||controls.editing())return
    save()
    const json=history.restore(model??grid,redo)
    if(!json)return
    const state=JSON.parse(json)
    const next=JSON.parse(state.layout)
    const current=JSON.parse(geometry.json)
    if(current.arrowAlpha)next.arrowAlpha=current.arrowAlpha
    const [r,c,y,x]=state.selection
    if(!model||model.row_count()+1!==session.rows||model.column_count()!==session.cols){
      session.selection=state.selection
      session.layout=JSON.stringify(next)
      restart({type:redo?'redo':'undo'})
      return
    }
    form.close(true)
    model.populate(grid)
    controls.configure({...next,expandRows:current.expandRows,subtables:current.subtables})
    grid.select(r,c,false);grid.select(y,x,true)
    grid.visit_edits((row,col,text)=>controls.publish({type:'edit',row,col,text,control:grid.control_kind(row,col)}))
    form.review.afterSort()
    controls.onSelection?.()
    controls.sync()
    controls.redraw()
    changed(redo?'redo':'undo')
  }
  for(const id of ['undo','redo']){
    $(id).hidden=!history||!enabled('history')
    $(id).onclick=()=>restore(id==='redo')
  }
  editor.addEventListener('keydown',e=>{
    if(!history||!enabled('history')||controls.editing()||e.isComposing||!(e.ctrlKey||e.metaKey))return
    const key=e.key.toLowerCase()
    if(key==='z'||key==='y'){e.preventDefault();restore(key==='y'||e.shiftKey)}
  },{signal})
  // 结构操作只追加，现有业务字段、固定列及多级表头的逻辑下标保持不变。
  function execute(type){
    if(!enabled(type)||!enabled('edit')||controls.commit()===false)return
    save()
    const [a,b,y,x]=grid.selection()
    const row=Math.min(a,y),col=Math.min(b,x),rows=Math.abs(y-a)+1,cols=Math.abs(b-x)+1
    try{
      if(type==='clear')return controls.clearRange()
      if(type==='addRow'||type==='addColumn'){
        if(!model)return
        if(type==='addRow'){
          const key=options.rowKey??'id'
          const data=JSON.parse(model.data_json())
          const ids=new Set(data.map(item=>item[key]))
          let id=data.length+1
          while(ids.has(id))id++
          const item=options.createRow?options.createRow({data,id}):{[key]:id,__editable:true}
          if(!item)return
          model.append_row(JSON.stringify(item),key)
        }else{
          const columns=JSON.parse(model.columns_json())
          let n=columns.length+1
          while(columns.some(c=>c.prop==='field'+n))n++
          const column=options.createColumn?options.createColumn({columns}):
            {label:'新增列 '+n,prop:'field'+n,editProps:{as:'input'}}
          if(!column)return
          model.append_column(JSON.stringify(column))
        }
        restart({type})
        return
      }
      const config=JSON.parse(geometry.json)
      const merges=config.merges??=[]
      const overlaps=m=>row<m.row+(m.rows??1)&&m.row<row+rows&&col<m.col+(m.cols??1)&&m.col<col+cols
      if(type==='merge'){
        if(!row||rows*cols<2)throw Error('请框选至少两个数据格')
        if(merges.some(overlaps))throw Error('选区包含合并区域，请先拆分')
        merges.push({row,col,rows,cols})
      }else if(type==='split'){
        if(!merges.some(overlaps))return
        config.merges=merges.filter(m=>!overlaps(m))
      }else return
      if(controls.configure(config)){controls.select(row,col,false,false);changed(type)}
    }catch(error){notify(error)}
  }
  const menu=$('context')
  function close(){
    if(menu.popover)menu.hidePopover()
    menu.hidden=true
  }
  document.addEventListener('pointerdown',e=>{if(!e.composedPath().includes(menu))close()},{capture:true,signal})
  document.addEventListener('keydown',e=>{if(e.key==='Escape')close()},{signal})
  sheet.addEventListener('scroll',close,{signal})
  canvas.oncontextmenu=e=>{
    if(!enabled('contextMenu'))return
    const rect=canvas.getBoundingClientRect()
    const px=Math.floor((e.clientX-rect.left)*dpr),py=Math.floor((e.clientY-rect.top)*dpr)
    if(grid.expansion_hit(px,py).length||grid.subtable_hit(px,py).length)return
    e.preventDefault()
    if(controls.commit()===false)return
    const [r,c]=grid.hit(px,py),[a,b,y,x]=grid.selection()
    if(r<Math.min(a,y)||r>Math.max(a,y)||c<Math.min(b,x)||c>Math.max(b,x))controls.select(r,c,false,false)
    menu.replaceChildren()
    for(const [action,label] of Object.entries({addRow:'新增行',addColumn:'新增列',merge:'合并选区',split:'拆分合并',clear:'清空选区'})){
      if(!enabled(action)||!enabled('edit')||(!model&&action.startsWith('add'))||(!r&&!action.startsWith('add')))continue
      const button=document.createElement('button')
      button.textContent=label
      button.onclick=()=>{close();execute(action)}
      menu.append(button)
    }
    menu.hidden=!menu.childElementCount
    if(!menu.hidden&&menu.showPopover){
      menu.popover='manual'
      menu.showPopover()
    }
    Object.assign(menu.style,{margin:'0',bottom:'auto',right:'auto',left:Math.max(0,Math.min(e.clientX,innerWidth-menu.offsetWidth))+'px',
      top:Math.max(0,Math.min(e.clientY,innerHeight-menu.offsetHeight))+'px'})
  }
  const totals=attachTotals({$,model,grid,canvas,options,session,dpr,zoom,enabled})
  installZoom({$,canvas,sheet,zoom,options,enabled,signal,restart,controls})
  if(history&&!session.initialized){record();session.initialized=true}
  updateButtons()
  return {changed,save,setSummaryValues:totals.setValues,invalidateTotals:totals.invalidate,project:totals.project,undo:()=>restore(false),redo:()=>restore(true),execute}
}

// 四个边缘使用独立的固定画布。滚动时复用聚合值，坐标由 Rust 提供，不通过命中试探推算可见行。
function attachTotals({$,model,grid,canvas,options,session,dpr,zoom,enabled}){
  const config=options.summary??{}
  const units=model?JSON.parse(model.units_json()):[]
  const columns=model?JSON.parse(model.field_headers()):[]
  const select=$('totalSide')
  const available=model&&enabled('summary')&&options.summary!==false
  select.hidden=!available
  select.value=available?(session.side??config.side??'none'):'none'
  const bar=$('totals'),frame=$('frame')
  let last='',values,dirty=true
  // 外部赋值只改变合计条。每次按完整快照替换，未指定的方向继续由 Rust 计算。
  // 保存序列化副本，避免调用方随后修改对象或表格缩放重建导致显示结果变化。
  function snapshot(input){
    if(input==null)return {}
    const isMap=v=>typeof v==='object'&&v!==null&&!Array.isArray(v)
    if(!isMap(input)||Object.keys(input).some(k=>k!=='columns'&&k!=='rows')){
      throw TypeError('请通过 columns 或 rows 指定外部合计')
    }
    const result={}
    for(const axis of ['columns','rows']){
      const items=input[axis]
      if(items==null)continue
      if(!isMap(items)||Object.values(items).some(v=>v!==null&&typeof v!=='string'&&!Number.isFinite(v))){
        throw TypeError('合计映射的值必须是有限数字、字符串或 null')
      }
      result[axis]=JSON.stringify(items)
    }
    return result
  }
  session.summaryValues??=snapshot(config.values)
  function setValues(input){
    if(!available)return
    session.summaryValues=snapshot(input)
    dirty=true
    project()
  }
  function side(){
    const edge=session.side=select.value
    frame.dataset.side=edge
    bar.hidden=edge==='none'
    frame.style.setProperty('--bar',Math.round((['left','right'].includes(edge)?config.width??98:config.height??34)*zoom)+'px')
    dirty=true
    last=''
  }
  select.onchange=()=>{side();project()}
  side()
  function project(){
    if(bar.hidden)return
    const vertical=['left','right'].includes(select.value)
    const key=[...grid.origin(),canvas.width,canvas.height,bar.clientWidth,bar.clientHeight].join()
    if(!dirty&&last===key)return
    const source=session.summaryValues[vertical?'rows':'columns']
    const external=source!==undefined
    if(dirty)values=JSON.parse(external
      ? model.external_totals(source,options.rowKey??'id',vertical)
      : model.totals(JSON.stringify(config.fields??[]),vertical))
    dirty=false;last=key
    bar.width=Math.round(bar.clientWidth*dpr);bar.height=Math.round(bar.clientHeight*dpr)
    const ctx=bar.getContext('2d')
    ctx.font='600 '+Math.round(14*dpr*zoom)+'px system-ui'
    ctx.textBaseline='middle'
    const boxes=grid.summary_boxes(vertical)
    for(let i=0;i<boxes.length;i+=5){
      const [index,start,size,low,high]=boxes.slice(i,i+5)
      const value=values[index-(vertical?1:0)]
      let text=value==null?'':external?String(value):String(Number(value.toPrecision(13)))
      if(index===0)text=(config.label??'合计')+(text?' '+text:'')
      // 上下合计可继承字段单位。左右跨字段合计不推断单位，避免混用金额和数量。
      const prop=vertical?undefined:columns[index]?.prop
      const context={index,value,text,prop,side:select.value,external}
      if(config.format)text=config.format(context)
      if(value!=null&&value!==''&&text!=null&&text!==''){
        const override=typeof config.unit==='function'?config.unit(context):config.unit
        const unit=(!vertical?config.units?.[prop]:undefined)??override??(vertical?'':units[index])
        if(unit)text+=' '+unit
      }
      const rect=vertical?[0,start+1,bar.width,size]:[start+1,0,size,bar.height]
      ctx.save();ctx.beginPath()
      if(vertical)ctx.rect(0,low+1,bar.width,high-low)
      else ctx.rect(low+1,0,high-low,bar.height)
      ctx.clip();ctx.beginPath();ctx.rect(...rect);ctx.clip()
      ctx.strokeStyle='#cbd5e1';ctx.strokeRect(...rect)
      ctx.fillStyle=config.color??'#1e4086'
      ctx.fillText(text,rect[0]+8*dpr,rect[1]+rect[3]/2)
      ctx.restore()
    }
  }
  return {project,setValues,invalidate(){dirty=true;project()}}
}

// 手势结束后从原始字号和逻辑布局重新栅格化，杜绝连续缩放位图造成的模糊。
function installZoom({$,sheet,canvas,zoom,options,enabled,signal,restart,controls}){
  const settings=options.zoom??{}
  const active=enabled('zoom')&&options.zoom!==false
  $('zoomTools').hidden=!active
  if(!active)return
  const min=Math.max(.5,settings.min??.5),max=Math.max(min,Math.min(3,settings.max??2))
  let pending=zoom,timer,distance=0,anchor
  function schedule(scale,x,y){
    pending=Math.min(max,Math.max(min,Math.round(scale*100)/100))
    const rect=canvas.getBoundingClientRect()
    anchor=[x==null?rect.width/2:x-rect.left,y==null?rect.height/2:y-rect.top]
    $('zoomValue').textContent=Math.round(pending*100)+'%'
    clearTimeout(timer)
    timer=setTimeout(apply,145)
  }
  function apply(){
    clearTimeout(timer)
    if(pending===zoom||signal.aborted)return
    if(controls.commit()===false){pending=zoom;return}
    restart({zoom:pending,anchor})
  }
  signal.addEventListener('abort',()=>clearTimeout(timer))
  $('zoomValue').textContent=Math.round(zoom*100)+'%'
  $('zoomValue').onclick=()=>schedule(1)
  $('zoomOut').onclick=()=>schedule(pending-.1)
  $('zoomIn').onclick=()=>schedule(pending+.1)
  if(settings.gestures===false||!enabled('gestures'))return
  sheet.addEventListener('wheel',e=>{
    if(!e.ctrlKey||e.composedPath().some(n=>n.tagName==='YL-CHILD'))return
    e.preventDefault();e.stopImmediatePropagation()
    schedule(pending*Math.exp(-e.deltaY*.002),e.clientX,e.clientY)
  },{capture:true,passive:false,signal})
  sheet.addEventListener('touchstart',e=>{
    if(e.touches.length!==2||e.composedPath().some(n=>n.tagName==='YL-CHILD'))return
    e.preventDefault()
    const [a,b]=e.touches
    distance=Math.hypot(a.clientX-b.clientX,a.clientY-b.clientY)
  },{passive:false,signal})
  sheet.addEventListener('touchmove',e=>{
    if(e.touches.length!==2||e.composedPath().some(n=>n.tagName==='YL-CHILD'))return
    e.preventDefault()
    const [a,b]=e.touches,d=Math.hypot(a.clientX-b.clientX,a.clientY-b.clientY)
    if(distance){schedule(pending*d/distance,(a.clientX+b.clientX)/2,(a.clientY+b.clientY)/2);clearTimeout(timer)}
    distance=d
  },{passive:false,signal})
  sheet.addEventListener('touchend',()=>{if(distance){distance=0;apply()}},{signal})
  sheet.addEventListener('touchcancel',()=>{distance=0;pending=zoom;clearTimeout(timer)},{signal})
}

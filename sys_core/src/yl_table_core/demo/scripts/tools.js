// 示例宿主只负责收集配置。最终的属性继承、文字测量及绘制使用同一套 Rust 实现。
export function attachTools({$,controls,grid,geometry,model,form,change,options={},details}){
  const horizontal=['left','center','right'],vertical=['top','middle','bottom']
  const scope=$('styleScope'),x=$('horizontal'),y=$('vertical'),wrap=$('lineMode')
  const columns=model?JSON.parse(model.field_headers()):[]
  const selected=()=>grid.selection().slice(2)
  const rowKey=options.rowKey??'id'
  const ascending=$('sortAsc'),descending=$('sortDesc')
  const allowed=col=>!!model&&options.sortable!==false&&(!Array.isArray(options.sortable)||options.sortable.includes(columns[col].prop))
  const field=()=>columns[selected()[1]]
  let config,serialized
  function refresh(){
    const [row,col]=selected()
    const [h,v]=grid.cell_alignment(row,col)
    if(serialized!==geometry.json){serialized=geometry.json;config=JSON.parse(serialized)}
    const style=scope.value==='table'?config:scope.value==='column'?config.columnAlignments?.[col]??{}:null
    x.value=style?style.align??config.align??'left':horizontal[h]
    y.value=style?style.verticalAlign??config.verticalAlign??'middle':vertical[v]
    wrap.value=(style?style.wrap??config.wrap??false:grid.cell_wrap(row,col))?'wrap':'ellipsis'
    $('formatTarget').textContent='R'+row+' · '+(field()?.label??'C'+col)
    ascending.disabled=descending.disabled=!allowed(col)
  }
  scope.onchange=refresh
  function update(name,value){
    const [row,col]=selected()
    const config=JSON.parse(geometry.json)
    let style=config
    if(scope.value==='column')style=((config.columnAlignments??={})[col]??={})
    if(scope.value==='cell'){
      const cells=config.cellAlignments??=[]
      style=cells.findLast(s=>s.row===row&&s.col===col)
      if(!style){style={row,col};cells.push(style)}
    }
    if(name)style[name]=value
    else for(const k of ['align','verticalAlign','wrap'])delete style[k]
    details.close()
    controls.configure(config)
    refresh()
  }
  x.onchange=()=>update('align',x.value)
  y.onchange=()=>update('verticalAlign',y.value)
  wrap.onchange=()=>update('wrap',wrap.value==='wrap')
  $('clearFormat').onclick=()=>update()
  $('sortTools').hidden=!model
  $('formatBar').disabled=false
  let request=0,last=-1,direction
  async function sort(col,order=col===last&&direction==='asc'?'desc':'asc'){
    if(!allowed(col)||controls.commit()===false)return
    details.close()
    const token=++request,source=model.data_json(),{label,prop}=columns[col]
    const status=$('sortStatus')
    status.textContent=label+' 排序中…'
    try{
      if(options.onSort){
        const result=await options.onSort({col,prop,label,order,rows:JSON.parse(source)})
        if(token!==request||controls.disposed)return
        if(controls.editing()||model.data_json()!==source)throw Error('排序期间数据有变化，请重新排序')
        const rows=Array.isArray(result)?result:result?.rows
        if(!Array.isArray(rows))throw Error('排序回调需要返回行数组或包含 rows 的对象')
        form.close(true)
        model.apply_sorted_rows(grid,JSON.stringify(rows),rowKey)
      }else{
        form.close(true)
        model.sort_column(grid,col,order==='desc')
      }
      grid.visit_edits((row,c,text)=>change({type:'edit',row,col:c,text,control:grid.control_kind(row,c)}))
      form.review.afterSort()
      form.describe()
      last=col
      direction=order
      status.textContent=label+(order==='asc'?' ↑ 升序':' ↓ 降序')
      controls.sync()
      controls.redraw()
    }catch(error){if(token===request)status.textContent=String(error)}
  }
  ascending.onclick=()=>sort(selected()[1],'asc')
  descending.onclick=()=>sort(selected()[1],'desc')
  controls.onSelection=refresh
  controls.onSort=sort
  refresh()
  return {sort,refresh}
}

// 回调只在宿主中执行。将布尔结果按逻辑坐标增量同步到各绘制分区。
// 可见格批量查询，避免为百万行示例预先创建所有单元格对象。
export function wrapRules({grid,model,cols,geometry,state,change,callback,report}){
  if(typeof callback!=='function')return
  const columns=model?JSON.parse(model.field_headers()):[]
  const overrides=new Map(),seen=new Set()
  let last='',config,layout,dirty=true
  function invalidate(event){
    if(event.type==='edit'){
      for(let c=0;c<cols;c++)seen.delete(event.row*cols+c)
    }else if(event.type==='paste'||event.type==='layout')seen.clear()
    else return
    dirty=true
  }
  function sync(width,height){
    const position=grid.origin().join(',')+','+width+','+height
    if(!dirty&&position===last)return
    dirty=false
    last=position
    if(layout!==geometry.json){
      layout=geometry.json
      config=JSON.parse(layout)
    }
    if(seen.size>65536)seen.clear()
    const targets=grid.wrap_targets(),updates=[],records=new Map()
    let changed=false
    for(let i=0;i<targets.length;i+=2){
      const row=targets[i],col=targets[i+1],id=row*cols+col
      if(seen.has(id))continue
      seen.add(id)
      if(model&&row&&!records.has(row))records.set(row,JSON.parse(model.row_json(row-1)))
      const record=records.get(row),prop=columns[col]?.prop
      const text=grid.demo_text(row,col,state.progress)
      const value=record?prop.split('.').reduce((v,k)=>v?.[k],record):text
      let wrap
      try{
        const result=callback({row,col,prop,text,value,record,wrap:config.columnAlignments?.[col]?.wrap??config.wrap??false})
        if(result!=null&&typeof result!=='boolean')throw Error('cellWrap 必须同步返回布尔值或 undefined')
        wrap=result??undefined
      }catch(error){report(String(error))}
      if(overrides.get(id)===wrap)continue
      if(wrap===undefined)overrides.delete(id)
      else overrides.set(id,wrap)
      grid.set_cell_wrap(row,col,wrap)
      updates.push([row,col,wrap])
      changed=true
    }
    if(changed)change({type:'wrap',cells:updates})
    return changed
  }
  function restore(){
    if(overrides.size)change({type:'wrap',cells:Array.from(overrides,([id,v])=>[Math.floor(id/cols),id%cols,v])})
  }
  return {sync,invalidate,restore}
}

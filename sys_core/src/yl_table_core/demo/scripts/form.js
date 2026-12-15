import { attachValidation } from './validation.js'
// 宿主转发指针坐标、提供输入法和画布。控件命中、浮层内容和草稿提交由 Rust 处理。
export function attachForm({model,grid,$,change,wake,signal,features={},events={},validation={}}){
  const columns=JSON.parse(model.field_headers())
  const review=attachValidation({model,grid,$,columns,change,wake,options:validation,select:(r,c)=>controls.select(r,c)})
  const notice=text=>{review.resetNotice();$('notice').textContent=text}
  // 函数保留在宿主侧。仅订阅的列需要跨 WASM 边界传递行快照，避免滚动时序列化业务数据。
  const listeners=columns.map(({prop},col)=>{
    if(!Object.hasOwn(events,prop))return
    model.watch_field(col,true)
    return events[prop]
  })
  function emit(col,name,value,context){
    try{
      const source=listeners[col]
      const handlers=typeof source==='function'?source(context):source
      const result=handlers?.[name]?.(value,context)
      if(result?.then)Promise.resolve(result).catch(error=>notice(String(error)))
    }catch(error){notice(String(error))}
  }
  function opened(r,c,open){
    if(!listeners[c])return
    emit(c,'on-open-change',open,{row:JSON.parse(model.row_json(r-1)),index:r-1,col:c,prop:columns[c].prop})
  }
  const layer=$('formPanel')
  let popup,anchor,viewport
  let controls
  // 所有行共用一枚 SVG。指针移动不修改单元格数据，也不会使整张缓存失效。
  const clear=$('clearField'),stage=$('stage'),editor=$('editor')
  let hovered,focusCell,clearCell
  function updateClear(){
    if(features.edit===false||features.clear===false){clear.hidden=true;return}
    if(!viewport)return
    const [sx,sy,w,h]=viewport
    const [r,c,icon]=hovered??focusCell??[]
    const focused=r===focusCell?.[0] && c===focusCell?.[1]
    const filled=r&&(focused?editor.value.length>0:!!grid.edited(r,c))
    const offset=r?model.clear_position(r-1,c,!!hovered,focused,!!icon,filled):-1
    if(offset<0){clear.hidden=true;clearCell=null;return}
    const [x,y,cw,ch,l,t,right,bottom]=grid.cell_box(r,c)
    const shift=(grid.cell_alignment(r,c)[1]-1)*Math.max(0,ch-h)/2
    const left=(x+cw-offset*h)/sx,top=(y+ch*0.5+shift)/sy
    if(left<l/sx||left>=right/sx||top<t/sy||top>=bottom/sy){clear.hidden=true;clearCell=null;return}
    clearCell=[r,c]
    clear.hidden=false
    clear.style.transform='translate('+Math.round(left-11)+'px,'+Math.round(top-11)+'px)'
  }
  // 缓存指针在视口中的位置。滚轮改变下方单元格时，浏览器可能不会发送新的移动事件。
  let pointer
  function point(e){
    if(e.target?.tagName==='YL-CHILD')return hoverReset()
    if(!viewport||e.pointerType==='touch'||e.buttons)return
    if(e.target===layer)return hoverReset()
    const box=stage.getBoundingClientRect()
    pointer=[e.clientX-box.left,e.clientY-box.top]
    updatePoint()
  }
  function updatePoint(){
    const [sx,sy,w,h,width,height]=viewport
    const x=pointer[0]*sx,y=pointer[1]*sy
    if(x<0||y<0||x>=width||y>=height)return hoverReset()
    const [r,c]=grid.hit(Math.floor(x),Math.floor(y))
    if(grid.expansion_hit(Math.floor(x),Math.floor(y)).length||grid.is_taken_over(r,c)||grid.subtable_hit(Math.floor(x),Math.floor(y)).length){
      hovered=null
      stage.style.cursor=grid.cursor_style('action')
      updateClear()
      return
    }
    const [left,top,cw,ch]=grid.cell_box(r,c)
    const inside=x>=left&&y>=top&&x<left+cw&&y<top+ch
    const right=(left+cw-x)/h
    hovered=inside?[r,c,right<0.7]:null
    const role=!inside?'outside':!r?'header':model.cell_cursor_role(r-1,c,right)
    const cursor=grid.cursor_style(role)
    if(stage.style.cursor!==cursor)stage.style.cursor=cursor
    updateClear()
  }
  stage.addEventListener('pointermove',point)
  stage.addEventListener('pointerleave',hoverReset)
  clear.onpointerdown=e=>{e.preventDefault();e.stopPropagation()}
  clear.onclick=e=>{
    e.preventDefault()
    if(!clearCell)return
    erase(...clearCell)
  }
  function erase(r,c,keyboard=false){
    if(!r||features.edit===false||features.clear===false)return
    if(keyboard&&model.control(r-1,c)!==1)return save(r,c,'')
    try{
      model.clear_input(r-1,c)
      controls.cancel()
      controls.select(r,c,false,false)
      refresh(r,c,'')
      hoverReset()
      notice('已清空'+columns[c].label)
      review.flush()
      wake()
    }catch(error){review.failure(error,r,c)}
  }
  function hoverReset(){pointer=null;hovered=null;stage.style.cursor=grid.cursor_style('cell');updateClear()}
  function focusEditor(cell){focusCell=cell;review.focused(cell);updateClear()}
  const active=()=>grid.selection().slice(2)
  const refresh=(r,c,text,control=model.control(r-1,c))=>{
    grid.edit(r,c,text)
    grid.set_control(r,c,control)
    if(pointer&&hovered?.[0]===r&&hovered[1]===c)updatePoint()
    change({type:'edit',row:r,col:c,text,control})
    if(!listeners[c])return
    const raw=model.take_change(r-1,c)
    if(!raw)return
    const context=JSON.parse(raw)
    for(const created of context.created)emit(c,'on-create',created,context)
    emit(c,'on-change',context.value,context)
  }
  function describe(){
    const [r,c]=active()
    const field=columns[c]
    $('fieldInfo').textContent=r?'第 '+r+' 行 · '+field.label+
      (model.editable(r-1,c)?' · 可编辑':' · 只读'):'表头 · '+field.label
  }
  function save(r,c,text,defer=false){
    try{
      const label=model.edit(r-1,c,text)
      refresh(r,c,label)
      notice('已更新第 '+r+' 行 · '+columns[c].label)
      if(!defer)review.flush()
      wake()
      return true
    }catch(error){review.failure(error,r,c);return false}
  }
  function paste(text){
    const [a,b,y,x]=grid.selection()
    const r=Math.min(a,y),c=Math.min(b,x)
    if(!r){review.failure('不能覆盖表头',r,c,'paste');throw Error('不能覆盖表头')}
    let cells
    try{
      cells=JSON.parse(model.paste(r-1,c,text))
    }catch(error){
      const detail=model.paste_issue()
      const problem=detail&&JSON.parse(detail)
      review.failure(problem?.message??error,problem?problem.index+1:r,problem?.col??c,'paste')
      throw error
    }
    for(const [i,j,label] of cells) refresh(i+1,j,label)
    const [i,j]=cells.at(-1)
    grid.select(r,c,false)
    grid.select(i+1,j,true)
    describe()
    notice('已粘贴 '+cells.length+' 格')
    review.flush()
    wake()
  }
  const reduced=()=>globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches??false
  let rolling=false,folding=false,sliding=false,side='bottom'
  function transition(now){
    const p=model.panel_fraction(now)
    const rest=(1-p)*100+'%'
    const clip={bottom:'0 0 '+rest+' 0',top:rest+' 0 0 0',right:'0 '+rest+' 0 0',left:'0 0 0 '+rest}
    layer.style.clipPath=p===1?'none':'inset('+clip[side]+' round 5px)'
    layer.style.opacity=String(1-(1-p)**3)
    if(popup?p===1:p===0){
      folding=false
      layer.hidden=!popup
    }
  }
  function toggle(r,c){
    try{
      if(reduced())refresh(r,c,model.toggle(r-1,c))
      else{
        const initial=model.animate_toggle(r-1,c,performance.now())
        refresh(r,c,model.text(r-1,c),initial)
        sliding=true
      }
      review.flush()
      wake()
    }catch(error){review.failure(error,r,c)}
  }
  // 仅在后台可以接受下一帧时发送控件增量，避免连续更改版本使在途帧全部失效。
  function animate(now,available){
    if(rolling&&popup){
      rolling=popup.sample_time(now,reduced())
      if(rolling)paint()
    }
    if(folding)transition(now)
    if(sliding&&available){
      const frames=model.switch_frames(now)
      sliding=frames.length>0
      for(let i=0;i<frames.length;i+=3){
        const row=frames[i]+1,col=frames[i+1],control=frames[i+2]
        grid.set_control(row,col,control)
        change({type:'control',row,col,control})
      }
    }
    return folding||sliding||rolling
  }
  function close(immediate=false){
    if(!popup)return
    dragList=null
    ignoreClick=false
    rolling=false
    popup.free()
    popup=null
    opened(...anchor,false)
    panelCursor('panel')
    layer.style.pointerEvents='none'
    folding=!immediate&&!reduced()
    if(!folding){layer.hidden=true;return}
    const now=performance.now()
    model.panel_transition(false,now,true)
    transition(now)
    wake()
  }
  function position(sx,sy,w,h,width,height){
    if(!viewport||viewport[0]!==sx||viewport[1]!==sy||viewport[4]!==width||viewport[5]!==height) viewport=[sx,sy,w,h,width,height]
    // 动画帧只要视口未动，就不必重新命中或改写清空按钮的位置。
    if(pointer){
      const [x,y]=grid.origin()
      if(pointer[2]!==x||pointer[3]!==y||pointer[4]!==viewport){
        pointer[2]=x
        pointer[3]=y
        pointer[4]=viewport
        updatePoint()
      }
    }else if(clearCell)updateClear()
    if(!popup)return
    const [x,y,cw,ch,l,t,right,bottom]=grid.cell_box(...anchor)
    if(x+cw<=l||y+ch<=t||x>=right||y>=bottom){close(true);controls?.cancel();return}
    const rect=popup.place(x/sx,y/sy,cw/sx,ch/sy,width/sx,height/sy)
    if(!rect.length){close(true);controls?.cancel();return}
    const [left,top,pw,ph]=rect
    side=top>=((y+ch)/sy)?'bottom':top+ph<=y/sy?'top':left>=((x+cw)/sx)?'right':left+pw<=x/sx?'left':'bottom'
    if(layer.style.left===left+'px' && layer.style.top===top+'px' &&
      layer.style.width===pw+'px' && layer.style.height===ph+'px')return
    Object.assign(layer.style,{left:left+'px',top:top+'px',width:pw+'px',height:ph+'px'})
  }
  function paint(){
    const scale=globalThis.devicePixelRatio||1
    const pw=Math.ceil(popup.width()*scale),ph=Math.ceil(popup.height()*scale)
    if(layer.width!==pw)layer.width=pw
    if(layer.height!==ph)layer.height=ph
    popup.paint(layer.getContext('2d'),scale)
    layer.hidden=false
    position(...viewport)
  }
  const hit=(r,c,right,vertical)=>r?model.control_hit(r-1,c,right,vertical):'readonly'
  function open(r,c,right=-1,vertical=0.5,create=false){
    close()
    const action=hit(r,c,right,vertical)
    try{
      if(action==='readonly'){notice('该单元格只读');return}
      if(action==='text'||action==='number'||create){
        $('editor').placeholder=columns[c].placeholder||'请输入'
        return action==='number'?'number':'text'
      }
      if(action==='select'||action==='date'){
        const now=new Date()
        const today=new Date(now.getTime()-now.getTimezoneOffset()*60000).toISOString().slice(0,10)
        const resume=folding&&anchor?.[0]===r&&anchor?.[1]===c
        anchor=[r,c]
        popup=model.panel(r-1,c,today)
        opened(r,c,true)
        layer.style.pointerEvents=''
        folding=!reduced()
        if(folding)model.panel_transition(true,performance.now(),resume)
        else Object.assign(layer.style,{opacity:'1',clipPath:'none'})
        paint()
        if(folding)transition(performance.now())
        wake()
        $('editor').placeholder=columns[c].placeholder||(action==='select'?'请选择':'请选择日期')
        return action
      }else{
        if(action==='toggle'){toggle(r,c);return}
        const text=model.step_number(r-1,c,action==='up')
        refresh(r,c,text)
        review.flush()
      }
      wake()
    }catch(error){close();review.failure(error,r,c)}
  }
  // 由 Rust 按滚动距离生成可见行。滚轮和触摸手势留在浮层内，不带动表格。
  let dragList=null,ignoreClick=false,panelRole='panel'
  function panelCursor(role){
    panelRole=role
    layer.style.cursor=grid.cursor_style(role)
  }
  function refreshCursors(){
    clear.style.cursor=grid.cursor_style('clear')
    panelCursor(panelRole)
    if(pointer)updatePoint()
  }
  const local=e=>{
    const box=layer.getBoundingClientRect()
    return [(e.clientX-box.left)*popup.width()/box.width,(e.clientY-box.top)*popup.height()/box.height]
  }
  // 由核心保存每列的连续滚动位置。点击或释放后复用表格刷新时钟执行吸附动画。
  function roll(){
    rolling=popup.sample_time(performance.now(),reduced())
    paint()
    wake()
  }
  layer.onwheel=e=>{
    if(!popup)return
    e.preventDefault()
    e.stopPropagation()
    const col=popup.time_column(...local(e))
    const delta=e.deltaY*(e.deltaMode===1?32:e.deltaMode===2?224:1)
    if(col>=0){
      popup.time_scroll(col,delta)
      roll()
    }else if(popup.scroll_by(delta))paint()
  }
  layer.onpointerdown=e=>{
    e.preventDefault()
    e.stopPropagation()
    ignoreClick=false
    if(!popup)return
    const [x,y]=local(e),track=popup.track()
    const col=popup.time_column(x,y)
    if(col>=0){
      dragList={id:e.pointerId,start:y,last:y,col}
      layer.setPointerCapture(e.pointerId)
      return
    }
    if(!track.length)return
    const bar=popup.on_scrollbar(x,y)
    if(bar&&(y<track[0]||y>track[0]+track[1])){
      popup.scroll_to_ratio((y-4-track[1]/2)/track[2])
      paint()
    }
    dragList={id:e.pointerId,start:y,last:y,ratio:popup.scroll_ratio(),travel:track[2],bar}
    if(bar)panelCursor('scrollbarDrag')
    ignoreClick=bar
    layer.setPointerCapture(e.pointerId)
  }
  layer.onpointermove=e=>{
    if(!popup)return
    const [x,y]=local(e)
    const d=dragList
    if(d&&d.id===e.pointerId){
      if(Math.abs(y-d.start)>3)ignoreClick=true
      if(!ignoreClick)return
      panelCursor(d.col!=null?'timeDrag':d.bar?'scrollbarDrag':'listDrag')
      if(d.col!=null){
        popup.time_drag(d.col,y-d.last,false)
        paint()
      }else if(d.bar?popup.scroll_to_ratio(d.ratio+(y-d.start)/d.travel):popup.scroll_by(d.last-y))paint()
      d.last=y
    }else{
      panelCursor(popup.panel_cursor_role(x,y))
      if(popup.hover(x,y))paint()
    }
  }
  layer.onpointerleave=()=>{if(popup&&popup.hover(-1,-1))paint()}
  layer.onpointerup=layer.onpointercancel=layer.onlostpointercapture=e=>{
    if(!dragList||dragList.id!==e.pointerId)return
    if(popup&&dragList.col!=null&&ignoreClick){
      popup.time_drag(dragList.col,0,true)
      roll()
    }
    dragList=null
    panelCursor(popup&&e.type!=='pointercancel'?popup.panel_cursor_role(...local(e)):'panel')
  }

  layer.onclick=e=>{
    if(!popup||ignoreClick)return
    const box=layer.getBoundingClientRect()
    const [r,c]=anchor
    try{
      const result=popup.click(model,(e.clientX-box.left)*popup.width()/box.width,
        (e.clientY-box.top)*popup.height()/box.height)
      if(result==='created'){
        editor.value=''
        paint()
      }else if(result==='stay') roll()
      else{
        close()
        controls.cancel()
        if(result==='saved'){refresh(r,c,model.text(r-1,c));review.flush()}
        if(result==='create')controls.begin(false,-1,0.5,true)
      }
      wake()
    }catch(error){review.failure(error,r,c)}
  }
  function validate(){
    if(controls?.commit()===false)return
    return review.validate()
  }
  function bind(input){
    controls=input
    document.addEventListener('pointerdown',e=>{const target=e.composedPath?.()[0]??e.target;if(target!==layer&&target!==clear&&target!==editor&&target!==$('validate'))close()},{capture:true,signal})
    document.addEventListener('keydown',e=>{
      if(features.escape===false||!popup||e.key!=='Escape')return
      e.preventDefault()
      e.stopPropagation()
      close()
      controls.cancel()
    },{capture:true,signal})
    // 保持编辑器焦点直到提交校验结束，防止失焦丢弃非法输入后又提示表单通过。
    $('validate').onpointerdown=e=>e.preventDefault()
    $('validate').onclick=validate
    $('resetRow').onclick=()=>{
      const [r]=active()
      if(!r)return notice('请选择数据行')
      if(controls.beforeReset?.(r-1)===false)return
      model.reset_row(r-1)
      columns.forEach((_,c)=>refresh(r,c,model.text(r-1,c)))
      describe()
      notice('已还原第 '+r+' 行')
      review.flush()
      wake()
    }
    $('toggleRow').onclick=()=>{
      const [r]=active()
      if(!r)return notice('请选择数据行')
      const editable=!JSON.parse(model.row_json(r-1)).__editable
      model.set_editable(r-1,editable)
      columns.forEach((_,c)=>refresh(r,c,model.text(r-1,c)))
      describe()
      notice(editable?'当前行已开启编辑':'当前行已设为只读')
      review.flush()
      wake()
    }
    if(model.row_count())controls.select(1,Math.min(1,columns.length-1))
  }
  function draft(col,editor){
    const raw=editor.value
    const formatted=model.format_input(col,raw)
    if(raw!==formatted){
      const pos=editor.selectionStart??raw.length
      const caret=pos===raw.length?formatted.length:model.format_input(col,raw.slice(0,pos)).length
      editor.value=formatted
      editor.setSelectionRange?.(caret,caret)
    }
    if(!popup)return
    popup.input(formatted)
    paint()
  }
  // 多选框的文本只负责过滤，回车和 Tab 提交当前勾选集合，不能把搜索词覆盖到数组。
  function commitSelect(r,c,query){
    if(!popup)return false
    if(!columns[c].multiple)return save(r,c,popup.resolve(model,query),true)
    try{
      refresh(r,c,popup.apply_multiple(model))
      wake()
      return true
    }catch(error){review.failure(error,r,c);return false}
  }
  const filterable=c=>columns[c].filterable!==false
  const interactive=(r,c)=>r>0 && model.control(r-1,c)!==0
  const isSwitch=(r,c)=>r>0&&[2,3].includes(model.control(r-1,c)&127)
  function clearRange(){
    const cells=JSON.parse(model.clear_selection(grid))
    for(const [r,c,text] of cells)refresh(r,c,text)
    notice('已清空 '+cells.length+' 格')
    review.flush()
    wake()
  }
  function commitDate(r,c){
    if(!popup)return save(r,c,editor.value,true)
    try{refresh(r,c,popup.confirm_date(model));wake();return true}
    catch(error){review.failure(error,r,c);return false}
  }
  return {commitDate,clearRange,erase,review,validate,setValidation:review.configure,refreshCursors,point,animate,isSwitch,toggle,focusEditor,open,save,paste,bind,describe,position,close,interactive,hit,draft,commitSelect,filterable}
}

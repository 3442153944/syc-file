// 这里仅处理浏览器坐标、输入法、滚动容器和剪贴板。数据坐标、选区、
// 编辑内容和矩形粘贴均由 Rust Grid 管理，避免滚动后写到复用的屏幕槽位。
export function attachInput({$,canvas,sheet,stage,grid,rows,cols,w,h,state,form,cursors,signal,features={},onMediaPaste,invalidate,onSeek,motion,dpr,geometry,canResize=()=>true,onResize,onChange=()=>{}}) {
  const editor=$('editor'), extent=$('extent'),suffix=$('editorUnit')
  let suffixKey='',suffixWidth=0
  // 指针只影响当前实例的宿主样式，不需要重建 GPU 缓存或通知数据线程。
  function setCursors(styles){
    if(styles!==undefined)grid.set_cursors(JSON.stringify(styles))
    stage.style.cursor=grid.cursor_style('cell')
    for(const role of ['selecting','pan','panning']){
      stage.style.setProperty('--'+role,grid.cursor_style(role))
    }
    editor.style.cursor=grid.cursor_style('editor')
    form?.refreshCursors()
  }
  setCursors(cursors)
  const [gap,radius,padding,stroke]=grid.editor_metrics()
  let [totalWidth,totalHeight]=grid.extent()
  let editKind=null
  let sx=1,sy=1,editing=null,composing=false,drag=null,space=false,pan=false,edgeFrame=0
  const clamp=(n,max)=>Math.min(max,Math.max(0,n))
  const focus=()=>editor.focus({preventScroll:true})
  const notice=text=>{$('notice').textContent=text}
  // 滚动时多数帧仍在同一行列。避免重复替换统计栏的文本节点，减少主线程布局工作。
  function label(id,text) {
    const element=$(id)
    if(element.textContent!==text) element.textContent=text
  }
  function active() {return grid.selection().slice(2)}
  function locate() {
    // 滑块先行时，命中测试和输入框必须读取正在展示的逻辑位置。
    if(motion?.active()) return
    grid.scroll_to(Math.round(sheet.scrollLeft*sx),Math.round(sheet.scrollTop*sy),canvas.width,canvas.height)
  }
  function visible(r,c) {
    const [x,y,cw,ch,l,t,right,bottom]=grid.cell_box(r,c)
    return x+cw>l&&y+ch>t&&x<right&&y<bottom
  }
  // 鼠标可能在一次屏幕刷新内上报多次。只把最后的位置写回原生滚动条，
  // 同一次显示回调随即采样实际偏移，不依赖浏览器下一轮 scroll 通知。
  function flushPan(){
    if(drag?.mode!=='pan'||!drag.pending) return
    drag.pending=false
    sheet.scrollTo(drag.left+drag.x-drag.clientX,drag.top+drag.y-drag.clientY)
  }
  function sync(now=performance.now()) {
    flushPan()
    if(drag?.mode==='resize'&&drag.pending&&canResize()) applySize()
    const sampling=motion?.active()??false
    if(sampling){
      const [x,y]=motion.sample(now)
      grid.scroll_to(x,y,canvas.width,canvas.height)
    }else locate()
    const [ar,ac,r,c]=grid.selection()
    const [startRow,startCol]=grid.hit(0,0)
    label('origin','视口起点 R'+(startRow+1)+' C'+(startCol+1))
    label('range','R'+(r+1)+' C'+(c+1)+'  ·  '+(Math.abs(r-ar)+1)+' × '+(Math.abs(c-ac)+1))
    // 原生输入框随逻辑单元格移动。滚动时不通过当前鼠标位置重新推算编辑目标。
    if(form) form.position(sx,sy,w,h,canvas.width,canvas.height)
    if(!editing) return sampling
    const [x,y,cw,ch,l,t,right,bottom]=grid.cell_box(...editing)
    const [horizontal,vertical]=grid.cell_alignment(...editing)
    const extra=Math.max(0,ch-h)
    const tail=form?Math.ceil(0.7*h):0
    const inset=Math.min(gap,Math.floor(Math.min(cw,ch)/4))+Math.max(1,Math.round(sx))
    const width=Math.max(1,cw-2*inset-stroke-tail),height=Math.max(1,ch-2*inset-stroke)
    const left=x+inset,top=y+inset
    // 输入框不覆盖四周的 GPU 边框和步进区。固定列与表头遮挡的部分同步裁剪。
    const clip=[(t-top)/sy,(left+width-right)/sx,(top+height-bottom)/sy,(l-left)/sx]
    Object.assign(editor.style,{left:left/sx+'px',top:top/sy+'px',width:width/sx+'px',height:height/sy+'px',
      clipPath:'inset('+clip.map(v=>Math.max(0,v)+'px').join(' ')+')',borderRadius:radius/sx+'px',
      textAlign:['left','center','right'][horizontal],
      padding:[extra*vertical/2/sy,Math.max(0,(padding-inset)/sx),extra*(2-vertical)/2/sy].join('px ')+'px',fontSize:h/sy*0.38+'px'})
    // 单位独立放在编辑区末尾，输入法、文本选区和剪贴板始终只接触真实值。
    const unit=grid.cell_unit(...editing)
    const size=h/sy*.38
    if(unit&&suffixKey!==size+'|'+unit){
      suffixKey=size+'|'+unit
      suffix.hidden=false
      suffix.textContent=unit
      suffix.style.fontSize=size+'px'
      suffixWidth=suffix.offsetWidth??size*Array.from(unit).length
    }
    const pad=Math.max(0,(padding-inset)/sx)
    const reserve=suffixWidth+size*.35
    suffix.hidden=!unit||width/sx<reserve+size+2*pad
    if(!suffix.hidden){
      const x0=(left+width)/sx-pad-suffixWidth
      const y0=top/sy+(height/sy-size+(vertical-1)*extra/sy)/2
      const bounds=[t/sy-y0,x0+suffixWidth-right/sx,y0+size-bottom/sy,l/sx-x0]
      editor.style.paddingRight=(pad+reserve)+'px'
      Object.assign(suffix.style,{left:x0+'px',top:y0+'px',clipPath:'inset('+bounds.map(v=>Math.max(0,v)+'px').join(' ')+')'})
    }else editor.style.paddingRight=pad+'px'
    return sampling
  }
  function resize(){
    motion?.cancel()
    // 先撑出原生滚动条，再用剩余空间计算 CSS 像素与 GPU 物理像素的比例。
    if(!extent.style.width) {extent.style.width=totalWidth+'px';extent.style.height=totalHeight+'px'}
    const width=sheet.clientWidth,height=sheet.clientHeight
    if(!width||!height) return
    if(dpr){
      canvas.width=Math.round(width*dpr)
      canvas.height=Math.round(height*dpr)
      onResize?.()
    }
    sx=dpr||canvas.width/width
    sy=dpr||canvas.height/height
    extent.style.width=Math.ceil(totalWidth/sx)+'px'
    extent.style.height=Math.ceil(totalHeight/sy)+'px'
    // 将表格位移折算为滑块的近似 CSS 像素，避免行数放大滤波器感知到的手速。
    motion?.set_scale(totalWidth/width,totalHeight/height)
    stage.style.width=width+'px'
    stage.style.height=height+'px'
    sync()
    invalidate()
  }
  resize()
  const observer=new ResizeObserver(resize)
  observer.observe(sheet)
  signal?.addEventListener('abort',()=>{observer.disconnect();cancelAnimationFrame(edgeFrame)})
  // scroll 事件不说明来自触摸板、滑块还是程序。滚轮序列和指针平移沿用
  // 原来的连续滚动路径，只有未被这些来源消费的桌面滚动才进入平滑过渡。
  let wheelUntil=0
  function interrupt(){
    if(!motion?.active()) return
    motion.cancel()
    const [left,top]=grid.origin()
    sheet.scrollTo(left/sx,top/sy)
    locate()
  }
  sheet.addEventListener('scroll',()=>{
    if(onSeek&&!drag&&performance.now()>=wheelUntil){
      const duration=Number($('smooth').value)
      if(duration>0&&motion){
        const [left,top]=grid.origin()
        motion.target(left,top,Math.round(sheet.scrollLeft*sx),Math.round(sheet.scrollTop*sy),
          performance.now(),duration)
      }else{
        motion?.cancel()
        locate()
        onSeek()
      }
    }
    invalidate(true)
  },{passive:true})
  sheet.addEventListener('wheel',e=>{
    invalidate(true)
    wheelUntil=performance.now()+180
    interrupt()
    if(e.shiftKey && !e.deltaX && e.deltaY) {
      e.preventDefault()
      sheet.scrollLeft+=e.deltaY*(e.deltaMode===1?w/sx:e.deltaMode===2?sheet.clientWidth:1)
    }
  },{passive:false})
  function reveal(r,c) {
    interrupt()
    locate()
    const [x,y,cw,ch,l,t,right,bottom]=grid.cell_box(r,c)
    const dx=x<l||cw>right-l?x-l:Math.max(0,x+cw-right)
    const dy=y<t||ch>bottom-t?y-t:Math.max(0,y+ch-bottom)
    if(dx) sheet.scrollLeft+=Math.sign(dx)*Math.ceil(Math.abs(dx)/sx)
    if(dy) sheet.scrollTop+=Math.sign(dy)*Math.ceil(Math.abs(dy)/sy)
    sync()
  }
  function select(r,c,extend=false,scroll=true) {
    grid.select(clamp(r,rows-1),clamp(c,cols-1),extend)
    if(scroll) reveal(...active())
    form?.review.resetNotice()
    notice('')
    form?.describe()
    api.onSelection?.()
    invalidate(true)
  }
  function hit(x,y) {
    locate()
    const box=canvas.getBoundingClientRect()
    return grid.hit(Math.floor(clamp((x-box.left)*sx,canvas.width-1)),
      Math.floor(clamp((y-box.top)*sy,canvas.height-1)))
  }
  function cursor() {stage.classList.toggle('pan',pan||space)}
  $('pan').onclick=()=>{
    pan=!pan
    $('pan').setAttribute('aria-pressed',String(pan))
    cursor()
  }
  $('home').onclick=()=>{select(0,0);focus()}

  // 框选越过视口时按指针与边缘的距离自动滚动。拖动结束即停止，
  // 即便指针停在画布外，捕获机制也保证能够收到抬起事件。
  function extendDrag() {
    edgeFrame=0
    if(!drag || drag.mode!=='select') return
    const box=canvas.getBoundingClientRect()
    const delta=(n,min,max)=>Math.max(-30,Math.min(30,n<min?n-min:n>max?n-max:0))
    const dx=delta(drag.x,box.left,box.right),dy=delta(drag.y,box.top,box.bottom)
    const x=sheet.scrollLeft,y=sheet.scrollTop
    if(dx||dy) sheet.scrollBy(dx,dy)
    const [r,c]=hit(drag.x,drag.y)
    const [oldR,oldC]=active()
    if(r!==oldR||c!==oldC) select(r,c,true,false)
    if(x!==sheet.scrollLeft||y!==sheet.scrollTop) edgeFrame=requestAnimationFrame(extendDrag)
  }
  // 仅在宿主传入布局时启用调节，触摸滑动仍交给浏览器的原生滚动容器。
  function boundary(e){
    if(!geometry||pan||space||e.shiftKey||e.pointerType==='touch')return []
    const box=canvas.getBoundingClientRect()
    return grid.resize_target(Math.max(0,Math.round((e.clientX-box.left)*sx)),
      Math.max(0,Math.round((e.clientY-box.top)*sy)),Math.round(3*sx))
  }
  const resizeCursor=axis=>axis?grid.cursor_style(axis===1?'columnResize':'rowResize'):''
  function requestSize(e){
    const x=drag.axis===1
    const delta=(x?e.clientX:e.clientY)-drag.start
    if(!Number.isFinite(delta))return
    const scale=x?sx:sy
    const minimum=Math.min(drag.size,Math.round((x?48:24)*scale))
    drag.pending=Math.max(minimum,Math.min(16384,drag.size+Math.round(delta*scale)*drag.dir))
  }
  // 每次都从按下时的原始尺寸计算，避免非整数缩放下反复舍入或把增量分摊给相邻列。
  function applySize(cancel=false){
    const size=cancel?drag.size:drag.pending
    drag.pending=0
    if(!size||size===drag.current)return
    const config=JSON.parse(drag.original)
    const field=['','columnWidths','rowHeights','headerHeights'][drag.axis]
    if(size!==drag.size)(config[field]??={})[drag.index]=size/(geometry?.scale||dpr||1)
    if(configure(config))drag.current=size
  }
  function configure(config){
    const json=JSON.stringify(config)
    try{grid.set_layout(json,geometry?.scale||dpr||1)}
    catch(error){notice(String(error));return false}
    geometry.json=json
    geometry.variable=true
    const bounds=grid.extent()
    totalWidth=bounds[0]
    totalHeight=bounds[1]
    extent.style.width=Math.ceil(totalWidth/sx)+'px'
    extent.style.height=Math.ceil(totalHeight/sy)+'px'
    motion?.set_scale(totalWidth/sheet.clientWidth,totalHeight/sheet.clientHeight)
    onChange({type:'layout',layout:json,dpr:geometry?.scale||dpr||1,extent:bounds})
    invalidate(true)
    return true
  }
  let hoveredExpansion=0
  function hoverExpansion(row){
    if(hoveredExpansion===row)return
    hoveredExpansion=row
    grid.hover_expansion(row)
    onChange({type:'expansionHover',row})
    invalidate(true)
  }
  canvas.onpointerleave=()=>{hoverExpansion(0);if(!drag)canvas.style.cursor=''}
  function insideCell(r,c,e){
    const box=canvas.getBoundingClientRect()
    const px=(e.clientX-box.left)*sx,py=(e.clientY-box.top)*sy
    const [x,y,w,h,l,t,right,bottom]=grid.cell_box(r,c)
    return px>=Math.max(x,l)&&px<Math.min(x+w,right)&&py>=Math.max(y,t)&&py<Math.min(y+h,bottom)
  }
  function childHit(e,expand=false){
    if(!api.subtables)return []
    const box=canvas.getBoundingClientRect()
    if(expand)return grid.expansion_hit(Math.floor((e.clientX-box.left)*sx),Math.floor((e.clientY-box.top)*sy))
    return grid.subtable_hit(Math.floor((e.clientX-box.left)*sx),Math.floor((e.clientY-box.top)*sy))
  }
  canvas.onpointerdown=e=>{
    if(e.pointerType==='touch'&&drag&&drag.mode==='tap'){drag=null;return}
    if(drag || e.button>1 || !e.isPrimary) return
    invalidate(true)
    interrupt()
    const move=pan||space||e.button===1
    const expansion=move?[]:childHit(e,true)
    if(expansion.length){
      e.preventDefault()
      if(expansion[1]){
        drag={mode:'expand',row:expansion[0],startX:e.clientX,startY:e.clientY,id:e.pointerId}
        canvas.setPointerCapture(e.pointerId)
      }
      return
    }
    const [axis,index,size,dir]=move?[]:boundary(e)
    if(axis){
      e.preventDefault()
      if(editing){
        const result=finish(true)
        if(result===false||result==='jump')return
      }
      drag={mode:'resize',id:e.pointerId,axis,index,size,dir,current:size,original:geometry.json,
        start:axis===1?e.clientX:e.clientY}
      canvas.style.cursor=resizeCursor(axis)
      canvas.setPointerCapture(e.pointerId)
      return
    }
    const child=move?[]:childHit(e)
    if(child.length){
      e.preventDefault()
      if(editing){
        const result=finish(true)
        if(result===false||result==='jump')return
      }
      drag={mode:'child',child,startX:e.clientX,startY:e.clientY,id:e.pointerId}
      canvas.setPointerCapture(e.pointerId)
      return
    }
    if(api.render&&!move&&!e.shiftKey){
      const [r,c]=hit(e.clientX,e.clientY)
      if(r&&!insideCell(r,c,e)){
        drag={mode:'outside',startX:e.clientX,startY:e.clientY,id:e.pointerId}
        canvas.setPointerCapture(e.pointerId)
        return
      }
    }
    // Switch 点击不移动表格选区，也不获取编辑器焦点。跨过拖动阈值后才开始框选。
    if(features.edit!==false&&form&&!move&&!e.shiftKey){
      const [r,c]=hit(e.clientX,e.clientY)
      if(!grid.is_taken_over(r,c)&&form.isSwitch(r,c)){
        e.preventDefault()
        drag={mode:'switch',id:e.pointerId,startX:e.clientX,startY:e.clientY,r,c,touch:e.pointerType==='touch'}
        canvas.setPointerCapture(e.pointerId)
        return
      }
    }
    if(editing){
      const result=finish(true)
      if(result===false||result==='jump'){e.preventDefault();return}
    }
    const mode=move?'pan':e.pointerType==='touch'?'tap':'select'
    drag={mode,startX:e.clientX,startY:e.clientY,extend:e.shiftKey,id:e.pointerId,x:e.clientX,y:e.clientY,left:sheet.scrollLeft,top:sheet.scrollTop}
    canvas.setPointerCapture(e.pointerId)
    if(mode==='tap') return
    e.preventDefault()
    if(move) stage.classList.add('dragging')
    else select(...hit(e.clientX,e.clientY),e.shiftKey,false)
    if(e.pointerType!=='touch') focus()
  }
  canvas.onpointermove=e=>{
    if(!drag){
      const expansion=childHit(e,true)
      hoverExpansion(expansion[1]&&!pan&&!space?expansion[0]:0)
      canvas.style.cursor=expansion.length&&!pan&&!space?grid.cursor_style(expansion[1]?'action':'cell'):resizeCursor(boundary(e)[0])
      return
    }
    if(drag.id!==e.pointerId) return
    if(drag.mode==='resize'){
      requestSize(e)
      invalidate(true)
      return
    }
    if(drag.mode==='switch'){
      if(Math.hypot(e.clientX-drag.startX,e.clientY-drag.startY)<6)return
      if(drag.touch||editing&&finish(true)===false){drag=null;return}
      drag.mode='select'
      drag.extend=true
      select(drag.r,drag.c,false,false)
      focus()
    }
    if(drag.mode==='pan'){
      drag.clientX=e.clientX
      drag.clientY=e.clientY
      drag.pending=true
      invalidate(true)
    } else if(drag.mode==='select'){
      if(!drag.selecting&&Math.hypot(e.clientX-drag.startX,e.clientY-drag.startY)>=6){
        drag.selecting=true
        stage.classList.add('selecting')
      }
      drag.x=e.clientX
      drag.y=e.clientY
      if(!edgeFrame) extendDrag()
    }
  }
  function endDrag(e) {
    if(drag?.id!==e.pointerId) return
    if(drag.mode==='resize'){
      if(e.type==='pointerup')requestSize(e)
      applySize(e.type!=='pointerup')
      drag=null
      canvas.style.cursor=''
      sync()
      return
    }
    if(drag.mode==='expand'){
      const {row,startX,startY}=drag
      drag=null
      if(e.type==='pointerup'&&Math.hypot(e.clientX-startX,e.clientY-startY)<6&&childHit(e,true)[0]===row){
        api.subtables.toggleRow(row)
      }
      return
    }
    if(drag.mode==='child'){
      const {child,startX,startY}=drag
      drag=null
      if(e.type==='pointerup'&&Math.hypot(e.clientX-startX,e.clientY-startY)<6&&childHit(e).join()===child.join()){
        api.subtables.click(child,e)
      }
      return
    }
    if(drag.mode==='outside'){
      const {startX,startY}=drag
      drag=null
      if(e.type==='pointerup'&&Math.hypot(e.clientX-startX,e.clientY-startY)<6)api.render?.click(0,0,e,false)
      return
    }
    if(drag.mode==='switch'){
      const {r,c,startX,startY}=drag
      drag=null
      if(e.type==='pointerup'&&Math.hypot(e.clientX-startX,e.clientY-startY)<6){
        const [row,col]=hit(e.clientX,e.clientY)
        if(row===r&&col===c&&api.render?.click(r,c,e)!==false&&form.hit(r,c,-1,0.5)==='toggle')form.toggle(r,c)
      }
      return
    }
    if(drag.mode==='pan'){
      if(e.type==='pointerup'){
        drag.clientX=e.clientX
        drag.clientY=e.clientY
        drag.pending=true
      }
      flushPan()
      locate()
      invalidate(true)
    }
    if(e.type==='pointerup'){
      if(drag.mode==='tap' && Math.hypot(e.clientX-drag.x,e.clientY-drag.y)<8)
        select(...hit(e.clientX,e.clientY),false,false)
      if(drag.mode==='select') select(...hit(e.clientX,e.clientY),true,false)
      // 仅短距离单击激活控件。平移、扩选和跨格拖动均不应修改业务值。
      const short=drag.mode!=='pan'&&!drag.selecting&&!drag.extend&&Math.hypot(e.clientX-drag.startX,e.clientY-drag.startY)<6
      let proceed=true
      if(short&&api.render){
        const [r,c]=hit(e.clientX,e.clientY)
        if(insideCell(r,c,e))proceed=api.render.click(r,c,e)!==false&&!grid.is_taken_over(r,c)
      }
      if(form&&short&&proceed){
        const [a,b,r,c]=grid.selection()
        const [cx,cy,cw,ch]=grid.cell_box(r,c)
        const offset=(e.clientX-canvas.getBoundingClientRect().left)*sx-cx
        const shift=(grid.cell_alignment(r,c)[1]-1)*Math.max(0,ch-h)/2
        const vertical=((e.clientY-canvas.getBoundingClientRect().top)*sy-cy-shift)/ch
        // 分组标题只负责布局，只有最末级列标题触发排序。
        const py=(e.clientY-canvas.getBoundingClientRect().top)*sy
        if(!r&&a===r&&b===c&&py>=cy&&py<cy+ch&&offset>=0&&offset<cw)api.onSort?.(c)
        if(a===r&&b===c&&r&&form.interactive(r,c)) begin(true,(cw-offset)/h,vertical)
      }
    }
    cancelAnimationFrame(edgeFrame)
    edgeFrame=0
    drag=null
    stage.classList.remove('dragging','selecting')
    if(e.type==='pointerup')form?.point(e)
  }
  canvas.onpointerup=canvas.onpointercancel=canvas.onlostpointercapture=endDrag
  canvas.ondblclick=e=>{
    if(boundary(e).length||childHit(e).length||childHit(e,true).length)return
    if(form && form.interactive(...hit(e.clientX,e.clientY)))return
    if(pan||space) return
    select(...hit(e.clientX,e.clientY))
    begin(true)
  }

  // 未编辑时输入框透明但可获得键盘焦点，保留原生输入法组合事件。
  // 双击和 F2 修改原值，直接打字覆盖原值。输入法选词时 Enter 不提交表格。
  function begin(keep,right=-1,vertical=0.5,create=false) {
    if(editing) return
    const [r,c]=active()
    if(features.edit===false||grid.is_taken_over(r,c))return
    select(r,c)
    const kind=form?form.open(r,c,right,vertical,create):'text'
    if(!kind)return
    editKind=kind
    editor.readOnly=kind==='select'&&!form.filterable(c)
    editor.inputMode=kind==='number'?'decimal':'text'
    editing=[r,c]
    firstCaret=null
    if(keep) editor.value=grid.demo_text(r,c,state.progress)
    sync()
    if(!editing)return
    editor.classList.add('active')
    focus()
    form?.focusEditor(editing)
    // 只在带入原值的这一刻收起选区。后续滚动、重绘及输入法组合期间保留用户的光标。
    if(keep){
      const end=editor.value.length
      editor.setSelectionRange(end,end)
    }
  }
  // 首击交给输入框定位。浏览器可能把连续中文切成词，也可能把带下划线的两段合成一个词。
  // 双击时只借用原生选区判断点击落在哪一侧，实际范围按标点、符号和空白分隔。
  let firstCaret=null
  editor.onclick=e=>{
    if(!editing||composing||e.button!==0||e.shiftKey)return
    const start=editor.selectionStart,end=editor.selectionEnd
    if(e.detail===1){
      firstCaret=start===end?start:null
    }else if(e.detail===2){
      const text=editor.value
      const anchor=firstCaret!==null&&firstCaret>=start&&firstCaret<=end?firstCaret:start
      firstCaret=null
      // 正则匹配索引与 setSelectionRange 都以 UTF-16 为单位，符号占两个码元时也不会错位。
      for(const match of text.matchAll(/[^\p{P}\p{S}\s]+/gu)){
        const left=match.index,right=left+match[0].length
        if(left>anchor)break
        if(right<anchor)continue
        if(start!==end&&(end<=left||start>=right))continue
        editor.setSelectionRange(left,right)
        return
      }
      // 直接双击分隔符时保留原生选择，避免误选相邻正文。
    }else if(e.detail===3){
      editor.setSelectionRange(0,editor.value.length)
    }
  }
  function finish(save,confirm=false,reviewing=false,enter=false) {
    if(!editing){form?.close();return}
    // 搜索词不是业务值。只有明确选中、回车或 Tab 才写入。
    if(editKind==='select'&&!confirm)save=false
    if(save && form){
      const saved=enter&&editKind==='date'&&form.commitDate?form.commitDate(...editing):editKind==='select'?form.commitSelect(...editing,editor.value):form.save(...editing,editor.value,true)
      if(!saved && (editor.getRootNode?.()??document).activeElement===editor) return false
    }else if(save && grid.edit(...editing,editor.value)) onChange({type:'edit',row:editing[0],col:editing[1],text:editor.value})
    form?.close()
    editing=null
    editor.readOnly=false
    form?.focusEditor(null)
    editKind=null
    composing=false
    editor.classList.remove('active')
    suffix.hidden=true
    Object.assign(editor.style,{left:'0px',top:'0px'})
    editor.value=''
    invalidate(true)
    if(save&&!reviewing&&form?.review.flush())return 'jump'
  }
  $('edit').onclick=()=>begin(true)
  editor.oncompositionstart=()=>{composing=true;begin(false)}
  editor.oncompositionend=()=>{composing=false;updateDraft()}
  editor.onbeforeinput=e=>{
    if(!editing && e.inputType.startsWith('insert')) {
      begin(false)
      if(!editing) e.preventDefault()
    }
  }
  editor.onblur=()=>{finish(true);space=false;cursor()}
  window.addEventListener('keyup',e=>{if(e.code==='Space'){space=false;cursor()}},{signal})
  function updateDraft(){
    form?.focusEditor(editing)
    if(!composing&&editing)form?.draft(editing[1],editor)
    invalidate(true)
  }
  editor.oninput=updateDraft
  function clearRange(){
    if(features.clear===false||features.edit===false)return
    if(form?.clearRange)return form.clearRange()
    const cells=grid.clear_range()
    for(let i=0;i<cells.length;i+=2)onChange({type:'edit',row:cells[i],col:cells[i+1],text:''})
    invalidate(true)
  }
  editor.onkeydown=e=>{
    if(e.isComposing || composing || e.keyCode===229) return
    if((e.key==='Escape'&&features.escape===false)||(e.key==='Enter'&&features.enter===false)||(e.key==='Tab'&&features.tab===false))return
    if(editing){
      if(!['Enter','Tab','Escape'].includes(e.key)) return
      e.preventDefault()
      const result=finish(e.key!=='Escape',true,false,e.key==='Enter')
      if(result===false||result==='jump')return
      if(e.key!=='Tab') return
    }
    const [r,c]=active()
    const key=e.key
    if(key==='Escape')form?.close()
    if(key==='Escape'){e.preventDefault();select(r,c,false,false);return}
    const movement={ArrowUp:[-1,0],ArrowDown:[1,0],ArrowLeft:[0,-1],ArrowRight:[0,1],
      Tab:[0,e.shiftKey?-1:1],PageUp:[-Math.floor(canvas.height/h),0],PageDown:[Math.floor(canvas.height/h),0]}
    if(Object.hasOwn(movement,key)){
      e.preventDefault()
      const [dr,dc]=movement[key]
      const next=key==='Tab'?grid.tab_target(!!e.shiftKey):grid.neighbor(r,c,dr,dc)
      select(...next,e.shiftKey && key!=='Tab')
    }else if(key==='F2'||key==='Enter'){
      e.preventDefault()
      begin(true)
    }else if(key===' '){
      e.preventDefault()
      if(features.edit!==false&&features.switchKey!==false&&form?.isSwitch(r,c)&&!grid.is_taken_over(r,c)){
        if(!e.repeat)form.toggle(r,c)
        return
      }
      space=true
      cursor()
    }else if(key==='Delete'||key==='Backspace'){
      e.preventDefault()
      clearRange()
    }else if(key.length===1 && !e.ctrlKey && !e.metaKey && !e.altKey){
      begin(false)
      if(!editing) e.preventDefault()
    }
  }

  // 快捷键使用浏览器原生事件，只有用户点击工具栏时才请求异步剪贴板权限。
  // 正在编辑的输入框保留系统文本复制粘贴行为，未编辑时按 TSV 处理整个矩形。
  function paste(text) {
    try {
      if(features.edit===false||features.paste===false)return
      try{grid.check_paste(text)}catch(error){notice(String(error));return}
      if(form){form.paste(text);api.onSelection?.();return}
      const selection=grid.selection()
      const count=grid.paste(text)
      onChange({type:'paste',selection,text})
      api.onSelection?.()
      notice('已粘贴 '+count+' 格')
      invalidate(true)
    } catch(error) {
      if(!form)notice(String(error))
    }
  }
  editor.oncopy=e=>{
    if(editing||!e.clipboardData) return
    e.preventDefault()
    e.clipboardData.setData('text/plain',grid.demo_copy(state.progress))
    notice('已复制选区')
  }
  editor.onpaste=e=>{
    if(editing||!e.clipboardData) return
    e.preventDefault()
    if(features.edit===false||features.paste===false)return
    const file=e.clipboardData.files?.[0]
    if(file){
      if(features.mediaPaste!==true||!onMediaPaste)return notice('未启用附件粘贴')
      const [row,col]=active(),target=grid.selection().join()
      if(grid.selection()[0]!==row||grid.selection()[1]!==col)return notice('请先选中一个附件单元格')
      if(grid.is_taken_over(row,col)||api.mediaAllowed?.(row,col)===false)return notice('该单元格不允许写入附件')
      const identity=api.identity?.(row)
      const before=grid.edited(row,col)
      Promise.resolve().then(()=>onMediaPaste({file,row,col})).then(link=>{
        if(signal?.aborted||identity!==api.identity?.(row)||target!==grid.selection().join()||editing||grid.edited(row,col)!==before)return
        if(typeof link!=='string'||!link||/^data:/i.test(link)||/[\r\n\t]/.test(link))throw Error('请返回单行的外部资源引用')
        paste(link)
      }).catch(e=>notice(String(e)))
      return
    }
    if(e.clipboardData.types.includes('text/plain')) paste(e.clipboardData.getData('text/plain'))
  }
  $('copy').onclick=async()=>{
    focus()
    try {await navigator.clipboard.writeText(grid.demo_copy(state.progress));notice('已复制选区')}
    catch {notice('浏览器未允许复制，请使用 Ctrl / ⌘ + C')}
  }
  $('paste').onclick=async()=>{
    focus()
    const target=grid.selection().join()
    try {
      const text=await navigator.clipboard.readText()
      if(target!==grid.selection().join()||editing) return notice('选区已改变，请重新粘贴')
      paste(text)
    } catch {notice('浏览器未允许读取，请使用 Ctrl / ⌘ + V')}
  }
  if(motion) $('smooth').onchange=()=>{motion.cancel();locate();invalidate(true)}
  const api={clearRange,sync,configure,editing:()=>!!editing,redraw:()=>invalidate(true),commit:()=>finish(true,true,true),setCursors,visible,select,begin,animate:form?.animate,cancel:()=>finish(false),destination:()=>motion?.destination()}
  return api
}

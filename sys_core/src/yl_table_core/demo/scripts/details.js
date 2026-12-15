// 气泡只接收已呈现帧的截断坐标，不在指针移动时重新测量字体。
export function placeDetail(anchor,focus,width,height,vw,vh){
  const gap=6,edge=8
  const clamp=(x,min,max)=>Math.max(min,Math.min(max,x))
  // 以目标格和焦点格四周为候选边界。优先完整展示，其次选择可滚动面积最大的区域。
  let best=null
  for(const box of [anchor,focus]){
    if(!box)continue
    const {l,t,r,b}=box
    for(const [left,top,right,bottom] of [
      [edge,b+gap,vw-edge,vh-edge],[edge,edge,vw-edge,t-gap],
      [r+gap,edge,vw-edge,vh-edge],[edge,edge,l-gap,vh-edge]
    ]){
      const w=Math.min(width,right-left),h=Math.min(height,bottom-top)
      if(w<Math.min(72,width)||h<Math.min(32,height))continue
      const x=clamp(anchor.l,left,right-w),y=clamp(anchor.t,top,bottom-h)
      if([anchor,focus].some(a=>a&&x<a.r&&x+w>a.l&&y<a.b&&y+h>a.t))continue
      const score=w*h-0.2*(Math.abs(x-anchor.l)+Math.abs(y-anchor.t))
      if(!best||score>best.score)best={x,y,w,h,score}
    }
  }
  return best
}

export function attachDetails({$,grid,canvas,sheet,cols,dpr,state,render,signal,options={}}){
  const tip=$('cellDetail'),editor=$('editor')
  let clipped=new Set(),timer,leave,key=-1
  const close=()=>{clearTimeout(timer);clearTimeout(leave);key=-1;tip.hidden=true}
  const later=()=>{clearTimeout(timer);if(tip.hidden)return close();clearTimeout(leave);leave=setTimeout(close,160)}
  const limit=(value,fallback)=>Number.isFinite(value)&&value>0?value:fallback
  let maxWidth=limit(options.maxWidth,360),maxHeight=limit(options.maxHeight,240)
  const maxW=$('detailWidth'),maxH=$('detailHeight')
  maxW.value=maxWidth
  maxH.value=maxHeight
  maxW.onchange=maxH.onchange=()=>{
    close()
    maxW.value=maxWidth=limit(maxW.valueAsNumber,360)
    maxH.value=maxHeight=limit(maxH.valueAsNumber,240)
  }
  const rect=(r,c,box)=>{
    const [x,y,w,h,l,t,right,bottom]=grid.cell_box(r,c)
    const a={l:box.left+Math.max(l,x)/dpr,t:box.top+Math.max(t,y)/dpr,
      r:box.left+Math.min(right,x+w)/dpr,b:box.top+Math.min(bottom,y+h)/dpr}
    return a.l<a.r&&a.t<a.b?a:null
  }
  function show(r,c){
    if(!clipped.has(r*cols+c)||!$('formPanel').hidden)return close()
    const box=canvas.getBoundingClientRect(),anchor=rect(r,c,box)
    if(!anchor)return close()
    const [, ,fr,fc]=grid.selection()
    const focus=rect(fr,fc,box)
    const text=render?.displayText(r,c)??grid.demo_text(r,c,state.progress)
    const unit=grid.cell_unit(r,c)
    tip.textContent=text&&unit?text+' '+unit:text
    tip.scrollTop=0
    Object.assign(tip.style,{visibility:'hidden',left:'0',top:'0',maxWidth:maxWidth+'px',maxHeight:maxHeight+'px',
      width:options.width?limit(options.width,maxWidth)+'px':'max-content',height:options.height?limit(options.height,maxHeight)+'px':'auto'})
    tip.hidden=false
    const fit=placeDetail(anchor,focus,tip.offsetWidth,tip.offsetHeight,innerWidth,innerHeight)
    if(!fit)return close()
    Object.assign(tip.style,{left:fit.x+'px',top:fit.y+'px',width:fit.w+'px',maxHeight:fit.h+'px',visibility:'visible'})
  }
  canvas.addEventListener('pointermove',e=>{
    if(e.buttons||e.pointerType==='touch'||options.enabled===false)return close()
    const box=canvas.getBoundingClientRect()
    const x=Math.floor((e.clientX-box.left)*dpr),y=Math.floor((e.clientY-box.top)*dpr)
    const [r,c]=grid.hit(x,y),id=r*cols+c
    const a=rect(r,c,box)
    // 从目标格跨过气泡间隙时保留原内容，允许指针进入详情滚动或复制。
    if(!tip.hidden&&key!==id){
      const b=tip.getBoundingClientRect()
      if(e.clientX>=b.left-8&&e.clientX<=b.right+8&&e.clientY>=b.top-8&&e.clientY<=b.bottom+8)return later()
    }
    if(!a||!clipped.has(id)||e.clientX<a.l||e.clientX>=a.r||e.clientY<a.t||e.clientY>=a.b)return later()
    clearTimeout(leave)
    if(key===id)return
    close()
    key=id
    timer=setTimeout(()=>show(r,c),options.delay??320)
  })
  tip.onpointerenter=()=>clearTimeout(leave)
  tip.addEventListener('wheel',e=>e.stopPropagation(),{passive:true})
  tip.onpointerleave=later
  canvas.addEventListener('pointerleave',later)
  canvas.addEventListener('pointerdown',close)
  editor.addEventListener('input',close)
  sheet.addEventListener('scroll',close,{signal})
  window.addEventListener('scroll',close,{signal})
  window.addEventListener('resize',close,{signal})
  window.addEventListener('keydown',close,{signal})
  return {close,frame(pairs){
    clipped=new Set()
    for(let i=0;i<pairs.length;i+=2)clipped.add(pairs[i]*cols+pairs[i+1])
    if(key>=0&&!clipped.has(key))close()
  }}
}

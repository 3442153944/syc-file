// 子表使用主表的初始化函数和同一份 WASM 模块。每个实例有自己的输入法、焦点、历史及滚动容器。
// 父表只维护占位和裁剪；收起或完全离屏后释放绘制线程，业务模型随子表 id 保留。
export function createMirrors({stage,grid,dpr,scale,options,session,mount,template,signal,show}){
  const retained=session.children??=new Map()
  const active=new Map()
  let items=[],last=''
  function stop(id){
    const entry=active.get(id)
    if(!entry)return
    const {state,host}=entry
    state.stop?.()
    state.abort?.abort()
    state.stop=null
    host.remove()
    active.delete(id)
  }
  signal.addEventListener('abort',()=>{for(const id of active.keys())stop(id)})
  function update(next){
    const ids=new Set(next.map(item=>item.s.id))
    for(const id of active.keys())if(!ids.has(id))stop(id)
    items=next
    last=''
    for(const {s,parent,source} of next){
      const key=JSON.stringify(source)
      let state=retained.get(s.id)
      if(state&&state.source!==key){
        stop(s.id)
        state.model?.free()
        state.history?.free()
        retained.delete(s.id)
        state=null
      }
      if(!state){
        state={source:key,parent}
        retained.set(s.id,state)
      }else{
        Object.assign(state.parent,parent)
        state.refresh?.()
      }
    }
  }
  function project(){
    const pos=[...grid.origin(),stage.clientWidth,stage.clientHeight,session.layoutRevision].join()
    if(pos===last)return
    last=pos
    for(const {s,parent,source} of items){
      if(s.header===false||s.mirror===false)continue
      const [x,y,w,h,l,t,right,bottom]=grid.subtable_box(parent.row,s.col)
      if(!w||x>=right||y>=bottom||x+w<=l||y+h<=t){stop(s.id);continue}
      const state=retained.get(s.id)
      const style={left:x/dpr+'px',top:y/dpr+'px',width:w/dpr+'px',height:h/dpr+'px',
        clipPath:'inset('+[t-y,x+w-right,y+h-bottom,l-x].map(v=>Math.max(0,v)/dpr+'px').join(' ')+')'}
      const existing=active.get(s.id)
      if(existing){
        Object.assign(existing.host.style,style)
        if(w!==existing.width&&!s.layout?.columnWidths){
          existing.width=w
          state.fit?.(widths(s,w))
        }
        continue
      }
      const host=document.createElement('yl-child')
      Object.assign(host.style,style)
      const root=host.attachShadow({mode:'open'})
      const css=document.createElement('style')
      css.textContent=document.querySelector('style').textContent+
        'main{padding:0;margin:0;max-width:none;height:100%}main>:not(#frame,#context,#cellDetail){display:none!important}'+
        '#frame{height:100%;grid-template-rows:minmax(0,1fr)}#sheet{height:100%!important;min-height:0;border:0}'+
        '#frame[data-side=top]{grid-template-rows:var(--bar) minmax(0,1fr)}#frame[data-side=bottom]{grid-template-rows:minmax(0,1fr) var(--bar)}'
      root.append(css,template.cloneNode(true))
      stage.append(host)
      active.set(s.id,{host,state,width:w})
      const child={...s,parent:state.parent,data:source,backend:s.backend??options.backend,
        features:{...options.features,...s.features},
        layout:{stickyHeader:true,rowHeight:s.rowHeight??32,columnWidths:widths(s,w),...s.layout},
        render:{images:options.render?.images??options.sharedImages,...s.render},
        onDataChange:(data,event)=>{
          s.onDataChange?.(data,event,state.parent)
          options.onSubtableChange?.({...state.parent,data,event})
        }}
      if(!s.layout?.columnWidths&&state.layout){
        const config=JSON.parse(state.layout)
        config.columnWidths=widths(s,w)
        state.layout=JSON.stringify(config)
      }
      if(state.inheritedScale!==scale/dpr){state.zoom=scale/dpr;state.inheritedScale=scale/dpr}
      mount(root,child,state,true).catch(e=>{show(String(e));stop(s.id)})
    }
  }
  function widths(s,w){
    const sum=s.columns.reduce((n,c)=>n+(c.weight??1),0)
    return Object.fromEntries(s.columns.map((c,i)=>[i,Math.max(48,w/scale*(c.weight??1)/sum)]))
  }
  return {update,project}
}

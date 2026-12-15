// 样式函数只在宿主执行。跨线程传输普通数据和解码后的像素，绘制和裁剪交给 Rust。
async function loadImages(sources,side,report){
  const entries=Object.entries(sources)
  if(!entries.length)return
  if(entries.length>64||!Number.isInteger(side)||side<1||side>1024)throw Error('图片库最多 64 张，每层边长为 1 到 1024 像素')
  const bytes=new Uint8Array(entries.length*side*side*4),ratios=new Float32Array(entries.length)
  const ids=new Map()
  const canvas=document.createElement('canvas')
  canvas.width=canvas.height=side
  const ctx=canvas.getContext('2d',{willReadFrequently:true})
  for(const [i,[name,source]] of entries.entries()){
    const image=new Image()
    image.crossOrigin='anonymous'
    const svg=typeof source==='string'&&source.trimStart().startsWith('<svg')
    const url=svg?URL.createObjectURL(new Blob([source],{type:'image/svg+xml'})):source
    ratios[i]=1
    try{
      image.src=url
      await image.decode()
      ctx.clearRect(0,0,side,side)
      ctx.drawImage(image,0,0,side,side)
      bytes.set(ctx.getImageData(0,0,side,side).data,i*side*side*4)
      ratios[i]=image.naturalWidth/image.naturalHeight||1
      ids.set(name,i+1)
    }catch{report('图片加载失败 '+name)}
    finally{if(svg)URL.revokeObjectURL(url)}
  }
  return {ids,data:{side,bytes,ratios}}
}

export async function createRender({config,grid,model,rows,cols,state,change,report,redraw,parent}){
  if(!config)return
  const sources=await loadImages(config.images??{},config.imageSize??256,report)
  return makeRenderer({config,grid,model,rows,cols,state,change,report,redraw,sources,owner:parent})
}

// 父表和子表共用回调解析与事件分发。子表只生成可序列化的绘制配置，复用父表的纹理库。
function makeRenderer({config,grid,model,rows,cols,state,change,report,redraw,sources,child,owner}){
  const fields=child?.columns??(model?JSON.parse(model.field_headers()):[])
  const parent=child?.parent??owner
  const read=(fn,ctx)=>typeof fn==='function'?fn(ctx):fn
  const id=name=>sources?.ids.get(name)??0
  const raw=new Map(),seen=new Set(),handlers=new Map()
  let dirty=true,last='',reset=false
  function normalize(style){
    const {text,tag,background,color,image,icon,size}=style
    const result={color,size,takeover:style.takeover,unit:style.unit}
    // 普通样式保留默认表单行为。指定控件类型时由 Render 接管，允许显式关闭接管。
    if(style.type){
      result.takeover=style.takeover??true
      switch(style.type){
        case 'button':result.tag='#2563eb';result.color=color??'#ffffff';break
        case 'link':result.color=color??'#1d4ed8';break
        case 'tag':case 'status':result.tag='#dcfce7';result.color=color??'#166534';break
        case 'progress':
          result.progress=Math.max(0,Math.min(1,Number(style.value??0)))
          if(!Number.isFinite(result.progress))throw Error('进度值必须是有限数字')
          result.text='';result.tag=color??'#2563eb';break
        case 'image':case 'icon':result.text='';break
        case 'text':break
        default:throw Error('未知渲染类型 '+style.type)
      }
    }
    if(text!=null)result.text=String(text)
    if(tag)result.tag=tag
    if(image!=null||icon!=null)result.image=id(image??icon)
    if(background)result.background=typeof background==='string'?background:{
      from:background.from,to:background.to,angle:background.angle??0,image:id(background.image)
    }
    return result
  }
  function context(row,col,record){
    const {prop,label}=fields[col]??{}
    const text=child?child.data[row][col]:grid.demo_text(row,col,state.progress)
    const value=record&&prop?prop.split('.').reduce((v,k)=>v?.[k],record):text
    return {row,col,record,value,text,prop,label,rows,cols,parent}
  }
  function evaluate(key,style,patch){
    const value=normalize(style)
    if(style.onClick||style.background?.onClick)handlers.set(key,{click:style.onClick,background:style.background?.onClick})
    else handlers.delete(key)
    const json=JSON.stringify(value)
    if(raw.get(key)===json||(!raw.has(key)&&json==='{}'))return
    raw.set(key,json)
    patch(value)
  }
  function sync(width,height){
    const pos=(child?'child':grid.origin().join(','))+','+width+','+height
    if(!dirty&&pos===last)return
    // 限制历史窗口的样式缓存。超限后用当前视口重建，连同 Worker 的旧覆盖一起释放。
    if(seen.size>Math.max(8192,cols*2))restore()
    const resized=last.split(',').slice(2).join(',')!==width+','+height
    last=pos
    dirty=false
    const patch={rows:{},columns:{},cells:[]}
    let changed=false
    try{
      if(resized||!seen.has('table')){
        const ctx={width,height,rows,cols,parent}
        const style={background:read(config.background,ctx),...read(config.tableStyle,ctx)}
        evaluate('table',style,v=>{patch.table=v;changed=true})
        seen.add('table')
      }
      const targets=child?child.targets:grid.wrap_targets(),records=new Map()
      for(let i=0;i<targets.length;i+=2){
        const row=targets[i],col=targets[i+1],rk='r'+row,ck='c'+col,key=row*cols+col
        if(seen.has(key))continue
        if(model&&row&&!records.has(row))records.set(row,JSON.parse(model.row_json(row-1)))
        const ctx=context(row,col,child?child.records[row]:records.get(row))
        if(!seen.has(rk)){
          const arg={row,record:ctx.record,rows,cols,parent}
          const style={...read(config.rowStyle,arg),...read(config.rows?.[row],arg)}
          evaluate(rk,style,v=>{patch.rows[row]=v;changed=true})
          seen.add(rk)
        }
        if(!seen.has(ck)){
          const arg={col,prop:ctx.prop,label:ctx.label,rows,cols,parent}
          const style={unit:child?.columns[col].unit,...read(config.columnStyle,arg),...read(config.columns?.[col],arg)}
          evaluate(ck,style,v=>{patch.columns[col]=v;changed=true})
          seen.add(ck)
        }
        const style={...read(config.renderRow,ctx),...read(config.renderColumn,ctx),
          ...read(config.cellStyle,ctx),...read(config.renderCell,ctx),...read(config.cells?.[row+','+col],ctx)}
        evaluate(key,style,v=>{patch.cells.push([row,col,v]);changed=true})
        seen.add(key)
      }
      if(changed||reset){
        const json=JSON.stringify(patch)
        if(!child)grid.set_render(json,reset)
        change({type:'render',json,replace:reset})
        reset=false
      }
    }catch(error){
      if(child)throw error
      report(String(error))
      // 不把未通过核心验证的样式同步给 Worker，下次刷新重新解析。
      raw.clear()
      seen.clear()
      reset=true
    }
  }
  function invalidate(event){
    if(event.type==='edit'){
      seen.delete('r'+event.row)
      for(let col=0;col<cols;col++)seen.delete(event.row*cols+col)
    }else if(['paste','layout'].includes(event.type))seen.clear()
    else return
    dirty=true
  }
  function refresh(){
    seen.clear()
    dirty=true
    redraw()
  }
  function restore(){
    // 重建绘制线程时只重发当前窗口，离屏内容重新进入视口后再生成。
    seen.clear();handlers.clear();raw.clear()
    reset=dirty=true
  }
  function click(row,col,event,inside=true){
    const record=child?child.records[row]:inside&&model&&row?JSON.parse(model.row_json(row-1)):undefined
    const ctx=inside?{...context(row,col,record),event}:{event,rows,cols}
    ctx.timeStamp=event.timeStamp
    const run=fn=>{
      if(typeof fn!=='function')return true
      try{
        const result=fn(ctx)
        if(result?.then)Promise.resolve(result).catch(e=>report(String(e)))
        return result!==false
      }catch(e){report(String(e));return false}
    }
    const table=handlers.get('table')
    if(!inside)return run(table?.background)&&run(config.onBackgroundClick)
    const cell=handlers.get(row*cols+col),column=handlers.get('c'+col),line=handlers.get('r'+row)
    // 由具体位置向外分发。同步返回 false 可阻止上层事件以及默认编辑、排序或开关切换。
    return run(cell?.click)&&run(config.onCellClick)&&run(column?.click)&&run(config.onColumnClick)
      &&run(line?.click)&&run(config.onRowClick)&&run(cell?.background??column?.background??line?.background??table?.background)
      &&run(config.onBackgroundClick)&&run(table?.click)
  }
  function displayText(row,col){
    // 详情与绘制使用同一份显示文本，复制及编辑仍从数据模型读取。
    for(const key of [row*cols+col,'c'+col,'r'+row,'table']){
      const rawStyle=raw.get(key)
      if(!rawStyle)continue
      const {text}=JSON.parse(rawStyle)
      if(text!==undefined)return text
    }
    return grid.demo_text(row,col,state.progress)
  }
  function compileChild(child){
    const rows=child.data.length,cols=child.columns.length
    const targets=[]
    for(let r=0;r<rows;r++)for(let c=0;c<cols;c++)targets.push(r,c)
    let plan
    const renderer=makeRenderer({config:child.render??{},rows,cols,report,sources,
      child:{...child,targets},change:e=>{plan=JSON.parse(e.json)}})
    renderer.sync(child.width,child.height)
    return {plan,click:renderer.click}
  }
  return {images:sources?.data,sync,invalidate,restore,refresh,click,displayText,compileChild}
}

export function renderSample(show,mode=()=>'gradient'){
  return {
    images:{
      folder:'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="#D88B18" d="M2 5Q2 3 4 3H10L13 6H20Q22 6 22 8V19H2Z"/><rect x="2" y="8" width="20" height="12" rx="2" fill="#F6BC4E"/></svg>',
      landscape:'<svg xmlns="http://www.w3.org/2000/svg" width="80" height="56" viewBox="0 0 80 56"><rect width="80" height="56" fill="#cce8fa" rx="8"/><circle cx="57" cy="14" r="8" fill="#ffd070"/><path fill="#408f97" d="M0 44 27 12 63 56H0Z"/><path fill="#185d74" d="M6 56 56 26 80 46V56Z"/></svg>',
      stripe:'<svg xmlns="http://www.w3.org/2000/svg" width="200" height="48"><rect width="200" height="48" fill="#edf6ff"/><path fill="#dbeafe" d="M130 48 158 0H200V48Z"/></svg>'
    },
    background:()=>({
      solid:'#f1f5fc',gradient:{from:'#ffffff',to:'#d1eeff',angle:12},image:{image:'stripe'}
    })[mode()],
    rowStyle:({row})=>row===0?{background:'#e9eff8'}:row===1?{background:{from:'#e1f7ef',to:'#edf4ff'}}:null,
    columnStyle:({col})=>col===0?{color:'#426281'}:null,
    // 第四行作为只读预览，编号列展示链接，单格可继续覆盖整行或整列的表现。
    renderRow:({row})=>row===4?{takeover:true,background:'#f0f9ff',color:'#17506b'}:null,
    renderColumn:({row,col,value})=>{
      if(row>1&&col===0)return {type:'link',onClick:()=>{show('查看任务 '+value);return false}}
      if(row&&col===1)return {icon:'folder',size:18}
      if(row&&col===3)return value===2?{tag:'#fee2e2',color:'#b91c1c'}:{tag:'#dbeafe',color:'#1e40af'}
    },
    cells:{
      '1,0':{image:'landscape',size:34,background:{image:'stripe'},onClick:({record})=>{show('图片点击 · '+record.name);return false}},
      '4,1':{type:'button',text:'查看任务',onClick:({record})=>{show('任务详情 · '+record.name);return false}},
      '3,1':{background:{from:'#fff4d5',to:'#fffbeb'},color:'#99520c'}
    },
    onCellClick:({row,col})=>show('单元格 '+row+' / '+col),
    onColumnClick:({label})=>show('列 · '+label,true),
    onRowClick:({row})=>show('行 · '+row,true),
    onBackgroundClick:()=>show('背景',true)
  }
}

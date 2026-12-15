// 主线程和 Worker 各有自己的 WASM 实例。输入端保留完整编辑状态供同步命中、
// 复制和输入法使用，后台只接收新增的写操作，不在滚动时复制整个数据模型。
export function applyChanges(grid,changes) {
  for(const change of changes){
    if(change.type==='render')grid.set_render(change.json,change.replace)
    else if(change.type==='units')grid.set_column_units(change.json)
    else if(change.type==='expansionHover')grid.hover_expansion(change.row)
    else if(change.type==='wrap'){
      for(const [r,c,wrap] of change.cells)grid.set_cell_wrap(r,c,wrap)
    }else if(change.type==='layout')grid.set_layout(change.layout,change.dpr)
    else if(change.type==='errors'){
      for(const [row,col,color] of change.cells)grid.set_error(row,col,color)
    }else if(change.type==='control') grid.set_control(change.row,change.col,change.control)
    else if(change.type==='edit'){
      grid.edit(change.row,change.col,change.text)
      if(change.control!=null) grid.set_control(change.row,change.col,change.control)
    }
    else {
      const [r,c,y,x]=change.selection
      grid.select(r,c,false)
      grid.select(y,x,true)
      grid.paste(change.text)
    }
  }
}

// 每个 Worker 持有自己的 WASM 网格。只传视口、选区和编辑增量，
// 测试值由 Rust 在实际绘制时生成，不再逐格跨越 JS 和 WASM 的边界。
// 无 WebGPU 时在相同的工作线程消费 Rust 生成的裁剪图元。读取像素提示浏览器优先采用软件表面。
export function softwareSurface(canvas,height,images){
  const ctx=canvas.getContext('2d',{alpha:false,willReadFrequently:true})
  if(!ctx)throw Error('无法创建软件画布')
  const rgb=v=>'rgb('+v.slice(0,3).join(',')+')'
  const textures=[]
  if(images){
    const {side,ratios,bytes}=images
    for(let i=0;i<ratios.length;i++){
      const surface=new OffscreenCanvas(side,side)
      surface.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(bytes.buffer,i*side*side*4,side*side*4),side),0,0)
      textures.push(surface)
    }
  }
  return frame=>{
    const {cells,line,stroke,focus,padding,unit,origin,star}=frame
    const overflow=[]
    ctx.fillStyle='#fff'
    ctx.fillRect(0,0,canvas.width,canvas.height)
    const font=Math.max(8,Math.round(height*.36))
    ctx.font=font+'px system-ui,sans-serif'
    ctx.textBaseline='middle'
    for(const [r,c,b,raw,color,control,error,active,[ax,ay,wrap],d] of cells){
      const [x,y,w,h,l,t,right,bottom]=b
      ctx.save()
      ctx.beginPath()
      ctx.rect(Math.max(x,l),Math.max(y,t),Math.min(x+w,right)-Math.max(x,l),Math.min(y+h,bottom)-Math.max(y,t))
      ctx.clip()
      const cx=x+w/2,cy=y+h/2
      let fill=rgb(color)
      if(d.end[3]){
        const dx=d.params[0]*w/2,dy=d.params[1]*h/2
        const g=ctx.createLinearGradient(cx-dx,cy-dy,cx+dx,cy+dy)
        g.addColorStop(0,fill);g.addColorStop(1,rgb(d.end));fill=g
      }
      ctx.fillStyle=fill;ctx.fillRect(x,y,w,h)
      const bg=textures[d.params[2]-1]
      if(bg)ctx.drawImage(bg,x,y,w,h)
      if(stroke){
        ctx.fillStyle=rgb(line);ctx.fillRect(x+w-stroke,y,stroke,h);ctx.fillRect(x,y+h-stroke,w,stroke)
      }
      const kind=control&127
      const ink=control>127?'#a6afbc':rgb(d.ink??[43,57,76])
      let left=x+padding,space=w-padding*2,text=raw
      const rect=(x,y,w,h,fill,r=4*unit)=>{
        ctx.beginPath();ctx.roundRect(x,y,Math.max(0,w),h,r);ctx.fillStyle=fill;ctx.fill()
      }
      if(d.expansion!=null){
        ctx.save();ctx.translate(cx,cy)
        if(d.expansion)ctx.rotate(Math.PI/2)
        ctx.beginPath();ctx.moveTo(-2*unit,-4*unit);ctx.lineTo(2*unit,0);ctx.lineTo(-2*unit,4*unit)
        ctx.strokeStyle=d.tag[3]?rgb(d.tag):ink;ctx.lineWidth=1.4*unit;ctx.stroke();ctx.restore()
      }else if(d.progress!=null){
        rect(left,cy-height*.09,space,height*.18,'#e0e7ef')
        rect(left,cy-height*.09,space*d.progress,height*.18,rgb(d.tag))
      }else if(kind===2||kind===3||kind>=8){
        const p=kind>=8?(kind-8)/119:kind-2
        const u=Math.min(height,h,w)*.24
        rect(cx-1.8*u,cy-u,3.6*u,2*u,p>.5?'#10b981':'#a0aec0',u)
        rect(cx+(-1.6+1.6*p)*u,cy-.8*u,1.6*u,1.6*u,'white',u)
      }else{
        const icon=textures[d.params[3]-1]
        if(icon){
          const size=Math.min((d.size||18)*unit,h,Math.max(0,space)),aspect=images.ratios[d.params[3]-1]
          const iw=size*Math.min(1,aspect),ih=size/Math.max(1,aspect)
          ctx.drawImage(icon,left,cy-ih/2,iw,ih);left+=iw+4*unit;space-=iw+4*unit
        }
        if([1,4,5].includes(kind)){
          space-=height*.52;ctx.fillStyle=error!=null?'#ef4444':ink
          ctx.fillText(kind===1?'⌃':kind===4?'⌄':'□',x+w-height*.48,cy-(kind===1?height*.14:0))
          if(kind===1)ctx.fillText('⌄',x+w-height*.48,cy+height*.12)
        }
        if(kind===7&&text.startsWith('*')){
          ctx.fillStyle=rgb(star);ctx.fillText('*',left,cy);left+=font*.7;space-=font*.7;text=text.slice(1)
        }
        const measure=v=>ctx.measureText(v).width
        // 单位是独立图元。与硬件路径一致，先为末尾单位和操作按钮留出空间。
        const suffix=text&&d.unit?d.unit:''
        const gap=height*.12+(d.tag[3]?4*unit:0)
        const showUnit=suffix&&space>=measure(suffix)+gap+font
        if(showUnit)space-=measure(suffix)+gap
        let lines=[''],clipped=false
        const max=wrap?Math.max(1,Math.floor(h/(font*1.2))):1
        for(const ch of text){
          if(measure(lines.at(-1)+ch)>space){
            if(lines.length===max){clipped=true;break}
            lines.push('')
          }
          lines[lines.length-1]+=ch
        }
        if((clipped||suffix&&!showUnit)&&r<0xffff0000)overflow.push(r+origin[0],c+origin[1])
        if(clipped){
          const last=Array.from(lines.pop())
          while(last.length&&measure(last.join('')+'…')>space)last.pop()
          lines.push(last.join('')+'…')
        }
        let ty=y+font*.6+ay*(h-lines.length*font*1.2)/2
        for(const [i,v] of lines.entries()){
          const tw=measure(v),tx=left+ax*(space-tw)/2
          if(v&&d.tag[3])rect(tx-4*unit,ty-font*.77,tw+8*unit,font*1.54,rgb(d.tag))
          ctx.fillStyle=ink;ctx.fillText(v,tx,ty)
          if(showUnit&&i===lines.length-1)ctx.fillText(suffix,tx+tw+gap,ty)
          ty+=font*1.2
        }
      }
      if(active||error!=null){
        ctx.lineWidth=unit;ctx.strokeStyle=error!=null?'#'+error.toString(16).padStart(6,'0'):rgb(focus)
        ctx.strokeRect(x+2*unit,y+2*unit,w-4*unit,h-4*unit)
      }
      ctx.restore()
    }
    return overflow
  }
}
async function workerMain() {
  let grid, renderer, surface, direct, software
  self.onmessage=async ({data})=>{
    try {
      if(data.init){
        const {module,bindings,font,rows,cols,w,h,width,height}=data
        if(typeof OffscreenCanvas==='undefined')throw Error('缺少 OffscreenCanvas')
        const {default:init,WebTable,Grid,FontLibrary}=await import(bindings)
        await init({module_or_path:module})
        grid=new Grid(rows,cols,w,h)
        if(data.layout)grid.set_layout(data.layout,data.dpr)
        direct=!!data.outputs
        surface=data.outputs?.[0]??new OffscreenCanvas(width,height)
        if(data.cpu){
          software=softwareSurface(surface,h,data.renderImages)
          self.postMessage({ready:true})
          return
        }
        if(!self.navigator.gpu)throw Error('Worker 无 WebGPU')
        // 展示时钟在主线程统一限帧，此处不再施加第二个 120 Hz 阈值。
        const library=new FontLibrary()
        // 只在初始化时连接所选字库。内置字体没有外部请求，分区之间不转发字体字节。
        for(const url of font?.urls??[]){
          const response=await fetch(url,{credentials:'omit'})
          if(!response.ok) throw Error('外接字体加载失败，HTTP '+response.status)
          library.register(new Uint8Array(await response.arrayBuffer()))
        }
        library.select(font?.family??'')
        renderer=await WebTable.create(surface,false,library,Math.ceil(width/w),Math.ceil(height/h),w,h)
        if(data.renderImages){
          const {side,bytes,ratios}=data.renderImages
          renderer.set_render_images(side,bytes,ratios)
        }
        if(direct) for(const output of data.outputs.slice(1)) renderer.add_output(output)
        self.postMessage({ready:true})
        return
      }
      const start=performance.now()
      applyChanges(grid,data.changes)
      const [r,c,y,x]=data.selection
      grid.select(r,c,false)
      grid.select(y,x,true)
      grid.paint_origin(data.x,data.y,surface.width,surface.height)
      if(software){
        const frame=JSON.parse(grid.cpu_frame(data.progress))
        const prepared=performance.now()
        const overflow=software(frame)
        const submitted=performance.now()
        const bitmap=surface.transferToImageBitmap()
        self.postMessage({bitmap,overflow,cells:frame.cells.length,gridMs:prepared-start,submitMs:submitted-prepared,bitmapMs:performance.now()-submitted},[bitmap])
        return
      }
      grid.draw_demo(renderer,data.progress,data.bounds??[])
      const prepared=performance.now()
      const cells=direct?renderer.present_to(data.slot,performance.now()):renderer.snapshot(performance.now())
      if(cells<0) throw Error('离屏画布暂时不可用')
      const submitted=performance.now()
      const bitmap=direct?null:surface.transferToImageBitmap()
      const overflow=renderer.overflow_cells?.()??[]
      self.postMessage({bitmap,overflow,slot:data.slot,cells,gridMs:prepared-start,
        submitMs:submitted-prepared,bitmapMs:direct?0:performance.now()-submitted},bitmap?[bitmap]:[])
    } catch(e) { self.postMessage({error:String(e)}) }
  }
}

// 单文件版不能依赖外部 Worker 地址。只向 Worker 发送编译好的模块、字体和初始尺寸一次。
export async function createWorker(config) {
  const script=[applyChanges,softwareSurface,workerMain].map(fn=>fn.toString()).join('\n')+'\nworkerMain()'
  const url=URL.createObjectURL(new Blob([script],{type:'text/javascript'}))
  const worker=new Worker(url)
  try {
    await new Promise((resolve,reject)=>{
      worker.onerror=e=>reject(Error(e.message))
      worker.onmessage=({data})=>data.ready?resolve():reject(Error(data.error))
      worker.postMessage({...config,init:true},config.outputs??[])
    })
    return worker
  } catch(e) {
    worker.terminate()
    throw e
  } finally { URL.revokeObjectURL(url) }
}

// 每个分区独立持有 Grid、排版缓存与 WebGPU 画布。分区按整行切开，
// 所有结果到齐才在同一次主线程回调中换图，避免上下半屏显示不同版本。
export async function parallelWorkers(config,edges,spawn=createWorker){
  const count=edges.length-1
  const bars=[]
  let parts=[],closed=false
  const pool={
    bars,
    postMessage(job){
      for(const bar of bars) bar.worker.postMessage({...job,y:job.y+bar.top})
    },
    terminate(){
      closed=true
      for(const bar of bars) bar.worker?.terminate()
      for(const part of parts) part?.bitmap?.close()
      parts=[]
    }
  }
  const tasks=Array.from({length:count},async(_,i)=>{
    const bar={top:edges[i],height:edges[i+1]-edges[i]}
    bars.push(bar)
    bar.worker=await spawn({...config,height:bar.height},bar)
    if(closed){bar.worker.terminate();return}
    bar.worker.onerror=e=>pool.onerror?.(e)
    bar.worker.onmessage=({data})=>{
      if(closed){data.bitmap?.close();return}
      if(data.error){pool.onmessage({data});return}
      parts[i]=data
      if(parts.filter(Boolean).length!==count) return
      const images=parts.map(p=>p.bitmap)
      const max=key=>Math.max(...parts.map(p=>p[key]??0))
      const result={overflow:parts.flatMap(p=>Array.from(p.overflow??[])),cells:parts.reduce((sum,p)=>sum+p.cells,0),
        gridMs:max('gridMs'),submitMs:max('submitMs'),bitmapMs:max('bitmapMs'),
        slot:parts[0].slot,bitmap:images[0]?{images,close(){for(const image of images) image.close()}}:null}
      parts=[]
      pool.onmessage({data:result})
    }
  })
  try{await Promise.all(tasks);return pool}
  catch(e){pool.terminate();throw e}
}

// WASM 返回紧凑的坐标数组。这里只负责把它与浏览器持有的编辑消息、图像生命周期连接起来。
export class FrameCache {
  constructor(api,options){
    const {width,height,rows,cols,w,h,padX,padY}=options
    Object.assign(this,options)
    // 变宽、变高时按真实像素总长预测。吸附轴使用当前视口的精确原点，不能平移旧表头。
    this.queue=options.extent?
      new api.FrameQueue(width,height,options.extent[1],options.extent[0],1,1,padX,padY):
      new api.FrameQueue(width,height,rows,cols,w,h,padX,padY)
    this.changes=[]
  }
  reset(){
    this.queue.reset()
    this.current=this.job=null
  }
  update(change){
    if(change.type==='layout'){
      this.extent=change.extent
      this.layout=change.layout
      this.queue.resize_content(...change.extent)
      // 尚未发给工作线程的连续尺寸更新只需保留最后一份完整布局。
      if(this.changes.at(-1)?.type==='layout')this.changes.pop()
    }else this.queue.changed()
    this.changes.push(change)
  }
  covers(...args){return this.queue.covers(...args)}
  request({x,y,selection,progress,now,seek,target}){
    if(target) this.queue.aim_at(target[0],target[1])
    const plan=this.queue.request(x,y,selection,progress,now??0,now!=null)
    if(!plan.length) return null
    this.job={x:plan[0],y:plan[1],viewX:x,viewY:y,selection,progress}
    if(seek&&!this.extent) this.job.bounds=this.queue.seek_bounds()
    return {...this.job,changes:this.changes.splice(0)}
  }
  complete(result,x,y,canvas){
    const job=this.job
    this.job=null
    if(!this.queue.complete(x,y,canvas?.width??this.width,canvas?.height??this.height,result.ms??0,!!canvas)){
      result.bitmap?.close()
      return false
    }
    this.current=job
    return true
  }
}

// 后台绘制内容，宿主默认接收位图，透明输入层始终留在主线程。滚动只平移完整画面，
// 画布归属和缓存原点不会改变命中测试使用的视口坐标。
export async function startDisplay({api,bindings,module,font,pipeline,canvas,grid,controls,
    mobile,rows,cols,w,h,$,params,fail,state,cache}) {
  const {width,height,dpr}=cache
  const {padX,padY}=cache
  const imageWidth=width+2*padX,imageHeight=height+2*padY
  const predict=params.get('predict')!=='0'
  const clock=new api.PresentationClock(mobile)
  let worker,context,ready,raf=0,timer,stopped=false
  let layers=[],dropped=0,catching=false
  const cores=globalThis.navigator?.hardwareConcurrency||4
  const limit=mobile?2:3
  const count=cache.sticky?1:Math.max(1,Math.min(limit,Math.floor(cores/2),Math.floor(Number(params.get('lanes')))||limit))
  let sent=0,deferred,lastStats=0,latest,seeks=0
  let seekX=-1,seekY=-1
  let waits=0,resumed=0,waitMs=0
  let previous='',total=0,idle=0,frames=0,submitted=0,start=performance.now()
  const planes=[[],[],[]]
  const overflowSlots=[]
  let front=-1,cursor=0,reused=0
  let ticks=0,movements=0,uncovered=0,lastX=0,lastY=0
  // 默认由宿主持有显示图层。只有显式选择直绘时，才转交不可收回的画布控制权。
  let cpu=params.get('backend')==='cpu'||typeof window!=='undefined'&&window.navigator&&!window.navigator.gpu
  let direct=!cpu&&params.get('present')==='direct'&&typeof canvas.transferControlToOffscreen==='function'
  function removeLayers(){
    for(const plane of planes){
      for(const element of plane) element.remove()
      plane.length=0
    }
    front=-1
  }

  // 转交前必须确定尺寸，且页面不得先调用 getContext。每个分区只初始化一次设备。
  async function spawn(config,bar={top:0,height:imageHeight}){
    const outputs=[]
    for(const plane of direct?planes:[planes[0]]){
      const element=document.createElement('canvas')
      element.className='content'
      element.width=imageWidth
      element.height=bar.height
      element.style.width=imageWidth/dpr+'px'
      element.style.height=bar.height/dpr+'px'
      element.style.top=bar.top/dpr+'px'
      element.style.opacity=direct?'0':'1'
      canvas.before(element)
      plane.push(element)
      if(direct) outputs.push(element.transferControlToOffscreen())
      else{
        let output=element.getContext('bitmaprenderer')
        if(!output){
          const fallback=element.getContext('2d')
          if(!fallback)throw Error('缺少可用的画布呈现接口')
          output={transferFromImageBitmap(bitmap){fallback.drawImage(bitmap,0,0);bitmap.close()}}
        }
        context=bar.context=output
      }
    }
    return pipeline.createWorker(direct?{...config,outputs}:config)
  }

  async function initialize(){
    const config={cpu,bindings,module,font,rows,cols,w,h,renderImages:controls.render?.images,width:imageWidth,height:imageHeight,layout:cache.layout,dpr:cache.scale??dpr}
    if(!cpu&&count>1 && pipeline.parallelWorkers){
      try{return await pipeline.parallelWorkers(config,api.row_bands(imageHeight,h,count),spawn)}
      catch(error){
        removeLayers()
        console.warn('分区初始化失败，改用单区绘制',error)
      }
    }
    return spawn(config)
  }

  // 后台不可用时明确报错，不能把排版和 GPU 提交退回输入线程。
  function receive(data){
    if(stopped){data.bitmap?.close();return}
    data.ms=performance.now()-sent
    if(data.error) {
      stopped=true
      worker.terminate()
      ready?.bitmap?.close()
      ready=null
      cancelAnimationFrame(raf)
      clearTimeout(timer)
      if(!cpu&&controls.recoverCpu)controls.recoverCpu(data.error)
      else fail(Error('后台绘制失败：'+data.error))
      return
    }
    // 图像呈现受刷新率限制，下一次计算不必等待合成。只消费上一轮帧预算内
    // 已采样的最新请求，防止后台自行循环、绕开手动限帧或无限堆积图像。
    const next=deferred
    deferred=null
    const [left,top]=grid.origin()
    if(cache.complete(data,left,top,canvas)){
      if(direct&&!mobile) cache.queue.remember(data.slot)
      if(ready){ready.bitmap?.close();dropped++}
      ready={...data,received:performance.now()}
    }else dropped++
    if(next&&!document.hidden&&!cache.changes.length&&next.x===left&&next.y===top){
      if(!restore(next.x,next.y,next.selection)) request(next)
      if(cache.job) resumed++
    }
    wake()
  }
  try {
    try{worker=await initialize()}
    catch(error){
      if(cpu)throw error
      removeLayers()
      direct=false
      cpu=true
      console.warn('GPU 初始化失败，切换至软件绘制',error)
      worker=await initialize()
    }
    layers=planes[0]
    worker.onmessage=e=>receive(e.data)
    worker.onerror=e=>receive({error:e.message||'Worker 异常'})
    $('status').textContent=(cpu?'CPU / Canvas 2D · ':'WebGPU · ')+(direct?'画布直绘':'位图传输')+' · '+
      (worker.bars?.length||1)+' 个 Rust 分区'+(predict?' · 预测开启':' · 预测关闭')
  } catch(error){
    stop()
    throw error
  }

  // 快速往返时，先看另两个已提交的画布是否仍覆盖目标。只交换显示槽，
  // 不重新生成文字或提交 GPU 指令；未展示的旧结果也不需要排队。
  function restore(x,y,selection){
    if(!direct||mobile||cache.covers(x,y,canvas.width,canvas.height)) return false
    const plan=cache.queue.restore(x,y,canvas.width,canvas.height,selection,state.progress)
    if(!plan.length) return false
    if(ready) dropped++
    ready={slot:plan[0],reused:true}
    cache.current={x:plan[1],y:plan[2],viewX:x,viewY:y}
    deferred=null
    return true
  }
  // 原生滚动条可能直接跳出整块缓存。收到位置时立即安排首个缺失的画面，
  // 后续事件只更新最新目标。实际展示和手动限帧仍由显示时钟统一控制。
  function seek(){
    if(stopped||document.hidden||!cache.current) return
    const [left,top]=grid.origin()
    seekX=left
    seekY=top
    if(cache.covers(seekX,seekY,canvas.width,canvas.height)) return
    const now=performance.now()
    if(clock.delay_ms(now)>0) return
    const selection=grid.selection()
    if(restore(seekX,seekY,selection)) return
    request({x:seekX,y:seekY,selection,progress:state.progress,seek:true})
  }
  function request(view) {
    if(cache.job){
      if(deferred && (deferred.x!==view.x || deferred.y!==view.y)) dropped++
      deferred=view
      return
    }
    const job=cache.request(view)
    if(!job) return
    if(job.bounds) seeks++
    // 一个分区只有一帧在途。续派时避开前台正在展示和即将展示的两个槽位。
    if(direct){
      // 轮换使用三个槽位，保留上一块和上上块区域供反向拖动立即切回。
      while(cursor===front||cursor===ready?.slot) cursor=(cursor+1)%planes.length
      job.slot=cursor
      cursor=(cursor+1)%planes.length
      if(!mobile) cache.queue.begin_write(job.slot)
    }
    sent=performance.now()
    worker.postMessage(job)
  }

  function accept() {
    if(!ready) return false
    const result=ready
    ready=null
    if(result.received!=null){
      waitMs+=performance.now()-result.received
      waits++
    }
    if(direct){
      if(front!==-1) for(const element of planes[front]) element.style.opacity='0'
      front=result.slot
      layers=planes[front]
      for(const element of layers) element.style.opacity='1'
    }else if(result.bitmap?.images){
      worker.bars.forEach((bar,i)=>bar.context.transferFromImageBitmap(result.bitmap.images[i]))
    }else if(result.bitmap) context.transferFromImageBitmap(result.bitmap)
    if(direct&&!result.reused)overflowSlots[result.slot]=result.overflow
    controls.details?.frame((result.reused?overflowSlots[result.slot]:result.overflow)??[])
    if(result.reused) reused++
    else {latest=result;total++}
    return true
  }

  function wake(input=false){
    if(stopped) return
    if(input===true) clock.note_input(performance.now())
    clearTimeout(timer)
    if(!document.hidden&&!raf&&!stopped) raf=requestAnimationFrame(tick)
  }
  function tick(now){
    raf=0
    try {
      const wait=clock.delay_ms(now)
      if(wait>0){
        if(wait<18) wake()
        else timer=setTimeout(wake,wait-8)
        return
      }
      controls.subtables?.sync()
      const sampling=controls.sync(now)
      controls.project?.()
      // 在途画面完成后再合并新样式，避免快速滚动不断淘汰尚未完成的帧。
      if(!cache.job)controls.render?.sync(canvas.width,canvas.height)
      if(controls.wrap?.sync(canvas.width,canvas.height))controls.onSelection?.()
      const [left,top]=grid.origin()
      const x=left,y=top
      ticks++
      if(x!==lastX||y!==lastY) movements++
      lastX=x
      lastY=y
      const selection=grid.selection()
      restore(x,y,selection)
      const updated=accept()
      const animating=controls.animate?.(now,!cache.job)
      const playing=state.animation && controls.visible(1,4) && grid.edited(1,4)===undefined
      // 后台繁忙时不生成中间进度帧，始终只发最新滚动位置和编辑增量。
      if(playing && !cache.job) state.progress=api.next_progress(state.progress)
      const seekTarget=(sampling||(x===seekX&&y===seekY))&&!cache.covers(x,y,canvas.width,canvas.height)
      seekX=seekY=-1
      request({x,y,selection,progress:state.progress,seek:seekTarget,
        target:sampling&&predict?controls.destination?.():null,
        now:predict&&!seekTarget?now:undefined})
      const missing= (cache.current!=null || x!==0 || y!==0) && !cache.covers(x,y,canvas.width,canvas.height)
      if(missing) uncovered++
      if(missing!==catching){
        catching=missing
        $('waiting').hidden=!missing
        canvas.style.pointerEvents=missing?'none':''
      }
      if(cache.current){
        // 超出缓存时保持最近一张已完成的采样画面。实际滚动位置和命中位置始终独立。
        const showX=missing?cache.current.viewX:x,showY=missing?cache.current.viewY:y
        const transform=missing&&!updated?previous:'translate3d('+((cache.current.x-showX)/dpr)+'px,'+
          ((cache.current.y-showY)/dpr)+'px,0)'
        if(previous!==transform || updated){
          for(const element of layers) element.style.transform=transform
          previous=transform
          frames++
          clock.submitted(now)
          submitted=now
        } else if(!cache.job && now-submitted>=990){
          $('idle').textContent=++idle
          submitted=now
        }
      }
      // 统计面板批量写入，避免高速滚动时逐帧替换多组文本节点。
      if(latest && (now-lastStats>=250 || !lastStats)){
        $('cells').textContent=latest.cells
        $('cost').textContent=latest.ms.toFixed(1)+' ms'
        $('draws').textContent=total
        $('dropped').textContent=dropped
        if(latest.gridMs!=null){
          $('timing').textContent=[latest.gridMs,latest.submitMs,latest.bitmapMs??0,
            waits?waitMs/waits:0].map(v=>v.toFixed(2)).join(' / ')
          $('resumed').textContent=resumed
        }
        waits=waitMs=0
        lastStats=now
        latest=null
      }
      if(now-start>=1000){
        const rate=n=>(n*1000/(now-start)).toFixed(1)
        $('fps').textContent=rate(frames)
        $('motion').textContent=[ticks,movements,uncovered].map(rate).join(' / ')
        $('reuse').textContent=reused
        $('seeks').textContent=seeks
        ticks=movements=uncovered=0
        start=now
        frames=0
      }
      // 空闲时只做统计检查，不重复提交 GPU 命令。新输入和后台返回都能提前唤醒。
      // 桌面和移动端都由 Rust 判断输入是否仍在活跃期，定时器和后台回调只唤醒一次。
      // 未改变的画面不计入 FPS，也不会触发后台绘制。
      if(animating||sampling||(playing && !cache.job)||clock.keep_sampling(now)) wake()
      else timer=setTimeout(wake,1000)
    } catch(error) {
      stopped=true
      worker?.terminate()
      ready?.bitmap?.close()
      fail(error)
    }
  }
  function visibility(){
    if(document.hidden){deferred=null;cancelAnimationFrame(raf);raf=0;clearTimeout(timer)}
    else wake()
  }
  document.addEventListener('visibilitychange',visibility)
  function stop(){
    stopped=true
    cancelAnimationFrame(raf)
    clearTimeout(timer)
    document.removeEventListener('visibilitychange',visibility)
    worker?.terminate()
    ready?.bitmap?.close()
    $('waiting').hidden=true
    canvas.style.pointerEvents=''
    removeLayers()
    cache.queue.free()
    clock.free()
  }
  return {wake,clock,stop,seek}
}

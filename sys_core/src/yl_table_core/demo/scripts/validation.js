// Rust 保存错误顺序并决定下一处位置。这里将坐标增量转给绘制线程，管理宿主消息和选区。
export function attachValidation({model,grid,$,columns,change,wake,select,options={}}){
  const marks=new Map()
  const editor=$('editor'),notice=$('notice')
  let config={},color,focus,temporary,revision=0
  const key=(row,col)=>row*columns.length+col
  function syncEditor(){
    editor.style.borderColor=focus&&marks.has(key(...focus))?config.color:''
    if(temporary)editor.style.borderColor=config.color
  }
  function send(cells){
    if(!cells.length)return
    for(const [row,col,rgb] of cells)grid.set_error(row,col,rgb)
    change({type:'errors',cells})
    syncEditor()
    wake()
  }
  function configure(next){
    const previous=color
    config={...config,...next}
    if(!/^#[\da-f]{6}$/i.test(config.color))config.color='#dc2626'
    color=parseInt(config.color.slice(1),16)
    if(color===previous)return
    if(notice.style.color)notice.style.color=config.color
    send(Array.from(marks.values(),e=>[e.index+1,e.col,color]))
  }
  configure(options)
  function report(source,first,errors=[first],count=errors.length){
    const message=(count>1?'共 '+count+' 处错误 · ':'')+
      (first.index>=0?'第 '+(first.index+1)+' 行 '+first.label+' · ':'')+first.message
    const ticket=++revision
    const fallback=()=>{
      if(ticket!==revision)return
      notice.style.color=config.color
      notice.textContent=message
    }
    notice.textContent=''
    if(typeof config.onError!=='function')return fallback()
    try{
      // 宿主可返回 false 请求内置提示。异常和 Promise 拒绝也要保留原始错误信息。
      const result=config.onError({source,first:{...first},errors:Array.from(errors,e=>({...e})),message})
      if(result===false)fallback()
      else if(result?.then)Promise.resolve(result).then(value=>{if(value===false)fallback()},fallback)
    }catch{fallback()}
  }
  function failure(error,r,c,source='edit'){
    const field=columns[c]
    if(focus&&focus[0]===r&&focus[1]===c){
      editor.style.borderColor=config.color
      if(!marks.has(key(r,c))){temporary=[r,c];send([[r,c,color]])}
    }
    report(source,{index:r-1,col:c,prop:field?.prop,label:field?.label??'',message:String(error)})
  }
  function validate(){
    const errors=JSON.parse(model.start_review())
    const changes=[]
    const old=new Set(marks.keys())
    marks.clear()
    for(const e of errors){
      const id=key(e.index+1,e.col)
      marks.set(id,e)
      if(!old.delete(id))changes.push([e.index+1,e.col,color])
    }
    for(const id of old)changes.push([Math.floor(id/columns.length),id%columns.length,undefined])
    send(changes)
    if(errors.length){
      const first=errors[0]
      if(config.autoJump!==false)select(first.index+1,first.col)
      report('validate',first,errors)
    }else success()
    return errors
  }
  function success(){
    revision++
    notice.style.color=''
    notice.textContent='所有可编辑行校验通过'
  }
  function flush(){
    const raw=model.take_review()
    if(!raw)return false
    const {changes,resolved,next,count}=JSON.parse(raw)
    send(changes.map(([index,col,error])=>{
      const id=key(index+1,col)
      if(error)marks.set(id,error)
      else marks.delete(id)
      return [index+1,col,error?color:undefined]
    }))
    if(!count){success();return false}
    const jump=resolved&&config.autoJump!==false&&config.continuous!==false
    if(jump)select(next.index+1,next.col)
    report('recheck',next,marks.values(),count)
    return jump
  }
  function restore(){
    if(temporary)change({type:'errors',cells:[[...temporary,color]]})
    if(marks.size)change({type:'errors',cells:Array.from(marks.values(),e=>[e.index+1,e.col,color])})
  }
  function focused(cell){
    if(temporary&&cell!==focus){
      const [r,c]=temporary
      temporary=null
      if(!marks.has(key(r,c)))send([[r,c,undefined]])
    }
    focus=cell
    syncEditor()
  }
  function resetNotice(){revision++;notice.style.color=''}
  // 排序后旧坐标不能继续标红。保留校验状态，重算标记时不抢走用户的选区。
  function afterSort(){
    if(!marks.size)return
    const old=config
    config={...old,autoJump:false}
    try{validate()}finally{config=old}
  }
  return {afterSort,validate,flush,configure,restore,focused,failure,resetNotice}
}

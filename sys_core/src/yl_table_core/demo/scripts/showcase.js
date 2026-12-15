// 示例导航仅改变当前 HTML 的查询参数，复制任意一个生成文件也能切换完整的三个场景。
export function sceneFor(params,dataset){
  const scene=params.get('scene')
  if(['scroll','form','layout'].includes(scene))return scene
  if((params.get('form')??dataset.form)!=='1')return 'scroll'
  return dataset.layout==='1'?'layout':'form'
}

export function setupPage({$,params,scene,mobile,custom}){
  const titles={scroll:'百万格滚动',form:'表单录入',layout:'布局与子表'}
  $('scenes').hidden=custom
  $('pageName').textContent=custom?'业务数据':titles[scene]
  document.title='云梯表格 · '+$('pageName').textContent
  function navigate(name,value){
    const next=new URLSearchParams(params)
    next.set(name,value)
    if(name==='scene')next.delete('form')
    location.search=next.toString()
  }
  for(const id of Object.keys(titles)){
    const button=$('scene-'+id)
    button.disabled=scene===id
    button.onclick=()=>navigate('scene',id)
  }
  for(const [key,value] of Object.entries({
    platform:mobile?'mobile':'desktop',
    present:params.get('present')==='direct'?'direct':'bitmap',
    backend:params.get('backend')==='cpu'?'cpu':'auto'
  })){
    const input=$(key)
    input.value=value
    input.onchange=()=>navigate(key,input.value)
  }
  $('settings').open=scene==='scroll'
}

const examples={
  number:[1,2,'输入数量后按 Enter。单位只参与显示，按 Ctrl + Z 可以撤销本次输入。'],
  date:[1,7,'点击日期后切换到时间选择，滚动时分列，再按 Enter 确认。'],
  group:[1,8,'在 5000 个分组中搜索，或直接滚动候选列表。'],
  tags:[1,9,'输入新标签或勾选已有标签，最多选择 3 项。'],
  wrap:[5,1,'切换长文字模式并拖动行边界。文字被截断时，悬停可查看完整内容。'],
  child:[2,1,'在格内子表编辑“类别”，或点击父行左侧箭头收起子表。'],
  far:[9500,74,'快速回拖滚动条，观察呈现帧率和缓存命中。点击“回到原点”返回。']
}

export function attachExamples({$,scene,model,controls,session,actions,custom}){
  if(custom)return
  $('examples').hidden=false
  const layout=scene==='layout'
  const targets=model?['number','date','group','tags','wrap']:['far']
  if(layout&&controls.subtables)targets.push('child')
  $('guide').textContent=model?'先试试“数量与单位”，再点击“校验全表”定位两处预留错误。':'拖动滚动条或开启连续更新，展开渲染设置查看分区耗时。'
  for(const id of targets){
    const button=$('try-'+id)
    button.hidden=false
    button.onclick=()=>{
      const result=controls.commit()
      if(result===false||result==='jump')return
      const [key,col,hint]=examples[id]
      // 排序后仍跳到原业务记录。样例子表按固定显示行挂载，入口也跟随该位置。
      const row=model&&id!=='child'?JSON.parse(model.data_json()).findIndex(v=>v.id===key)+1:key
      if(!row)return
      if(id==='child'&&!controls.subtables.toggle('summary',true))return
      controls.select(row,col)
      $('guide').textContent=hint
      $('editor').focus({preventScroll:true})
    }
  }
  if(!model||$('totalSide').hidden)return
  const source=$('summarySource')
  source.hidden=false
  source.value=session.externalExample?'external':'internal'
  const side=$('totalSide')
  const updateSide=side.onchange
  side.onchange=()=>{
    updateSide()
    // 示例只提供按字段汇总的数据，切换到逐行合计时同步还原来源选择。
    if(session.externalExample&&['left','right'].includes(side.value)){
      session.externalExample=false
      source.value='internal'
      actions.setSummaryValues(null)
      $('guide').textContent='左右合计按行计算。外部示例按数量列汇总，选择后会显示在底部。'
    }
  }
  source.onchange=()=>{
    session.externalExample=source.value==='external'
    // 外部示例模拟服务端跨页总量，刻意与当前表内求和结果区分。
    if(!['top','bottom'].includes($('totalSide').value)){
      $('totalSide').value='bottom'
      $('totalSide').onchange()
    }
    actions.setSummaryValues(session.externalExample?{columns:{qty:'12,800'}}:null)
    $('guide').textContent=session.externalExample?
      '模拟服务端总量为 12,800 件。修改任意数量，合计保持不变。':'合计已切回当前数据，修改数量后自动更新。'
  }
}

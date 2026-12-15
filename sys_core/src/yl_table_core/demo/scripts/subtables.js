// 子表数据与点击函数在宿主侧关联；跨线程只发送行列内容、列权重和渲染计划。
// 行下子表跟随父行滚动，格内子表跟随父格的宽度和冻结区域。
export function attachSubtables({specs,model,grid,controls,geometry,render,canvas,dpr,rowKey='id',report,onExpandChange,mirrors}){
  if(!specs?.length)return
  const opened=new Set(),byId=new Map()
  for(const s of specs){
    if(!s.id||byId.has(s.id))throw Error('每个子表需要唯一的 id')
    byId.set(s.id,s)
    if(s.expanded===true)opened.add(s.id)
  }
  let mounted=[],pending=false,groups=new Map()
  function rebuild(){
    pending=false
    try{
      const layout=JSON.parse(geometry.json),next=[],tables=[],rows=new Map(),expandRows={}
      let rowMap
      for(const s of specs){
        let row=s.row
        if(s.parentKey!==undefined){
          if(!model)throw Error('按行键挂载子表需要业务数据')
          rowMap??=new Map(JSON.parse(model.data_json()).map((v,i)=>[v[rowKey],i+1]))
          row=rowMap.get(s.parentKey)
          if(!row)continue
        }
        if(!Number.isInteger(row)||row<=0)throw Error('子表需要有效的父行号')
        if(!rows.has(row))rows.set(row,[])
        rows.get(row).push(s.id)
        expandRows[row]=!!expandRows[row]||opened.has(s.id)
        if(!opened.has(s.id))continue
        const parent={id:s.id,row,col:s.col,record:model?JSON.parse(model.row_json(row-1)):undefined}
        const source=typeof s.data==='function'?s.data(parent):s.data
        if(!Array.isArray(source)||!s.columns?.length)throw Error('子表需要 columns 和 data')
        const records=s.header===false?[...source]:[undefined,...source]
        if(!records.length){
          // 无表头的空子表也保留可见的空状态，避免箭头展开后没有内容。
          records.push(Object.create(null))
        }
        const data=records.map(record=>s.columns.map(({label,prop})=>record===undefined?
          String(label??prop):String(prop.split('.').reduce((obj,k)=>obj?.[k],record)??'')))
        if(s.header===false&&!source.length)data[0][0]='暂无数据'
        const height=(s.rowHeight??32)*data.length
        const width=(s.col==null?canvas.width:grid.cell_box(row,s.col)[2])/dpr
        const live=mirrors&&s.header!==false&&s.mirror!==false
        const child=live?{}:render.compileChild({columns:s.columns,data,records,parent,width,height,render:s.render})
        if(mirrors)child.instance={s,parent,source}
        // 交互实例独立绘制时父表只需要一个占位区域。超出的数据由子表自己的滚动容器承载。
        if(live)tables.push({row,col:s.col,rowHeight:s.height??Math.min(360,height),weights:[1],data:[['']]})
        else tables.push({row,col:s.col,weights:s.columns.map(c=>c.weight??1),rowHeight:s.rowHeight,data,render:child.plan})
        next.push(child)
      }
      const previous=JSON.stringify([layout.subtables,layout.expandRows])
      layout.subtables=tables
      layout.expandRows=expandRows
      if(previous!==JSON.stringify([tables,expandRows])&&!controls.configure(layout))return false
      groups=rows
      mounted=next
      mirrors?.update(next.map(item=>item.instance))
      return true
    }catch(error){report(String(error));return false}
  }
  // 同一行的多个子表共用展开箭头。批量操作只提交一次布局，失败时保留原状态。
  function setExpanded(ids,expand){
    for(const id of ids)if(!byId.has(id))throw Error('未知子表 '+id)
    if(!ids.some(id=>opened.has(id)!==expand))return true
    const result=controls.commit()
    if(result===false||result==='jump')return false
    const before=[...opened]
    for(const id of ids)expand?opened.add(id):opened.delete(id)
    if(!rebuild()){
      opened.clear()
      for(const id of before)opened.add(id)
      return false
    }
    controls.sync()
    controls.redraw()
    onExpandChange?.([...opened],{ids,expanded:expand})
    return true
  }
  function toggle(id,expand=!opened.has(id)){return setExpanded([id],expand)}
  function toggleRow(row){
    const ids=groups.get(row)??[]
    return setExpanded(ids,!ids.some(id=>opened.has(id)))
  }
  function invalidate(e){
    // 排序和粘贴会连续写入多个字段，在同一显示帧中只重建一次。
    if(e.type==='edit'||e.type==='paste')pending=true
  }
  rebuild()
  return {toggle,toggleRow,expandAll:()=>setExpanded([...byId.keys()],true),
    collapseAll:()=>setExpanded([...byId.keys()],false),invalidate,expanded:id=>opened.has(id),refresh:rebuild,
    sync(){if(pending)rebuild()},
    keys:()=>[...opened],
    click([index,r,c],event){mounted[index]?.click?.(r,c,event)}}
}

export function subtableSample(show){
  return [
    {id:'files',expanded:true,row:1,rowHeight:32,
      columns:[{label:'同步文件',prop:'name',weight:4},{label:'进度',prop:'percent',weight:3},
        {label:'状态',prop:'status',weight:2},{label:'操作',prop:'action',weight:2}],
      data:[{name:'项目资料.pdf',percent:100,status:'完成'},{name:'现场记录.jpg',percent:56,status:'同步中'}],
      render:{
        rowStyle:({row})=>({background:row?(row%2?'#ffffff':'#f7f9fc'):'#edf3fb',color:'#27486a'}),
        renderColumn:({row,prop,value})=>{
          if(!row)return
          if(prop==='name')return {icon:'folder',size:16}
          if(prop==='percent')return {type:'progress',value:value/100,color:value===100?'#10b981':'#2563eb'}
          if(prop==='status')return {type:'status',tag:value==='完成'?'#d1fae5':'#dbeafe',color:'#17506b'}
        },
        renderCell:({row,prop,record,parent})=>row&&prop==='action'?{
          type:'button',text:'查看',onClick:()=>{show('第 '+parent.row+' 行 · 查看 '+record.name);return false}
        }:null,
        onCellClick:({row,label,parent})=>show(parent.id+' 子表 · 第 '+row+' 行 · '+label)
      }
    },
    {id:'summary',expanded:true,row:2,col:1,rowHeight:30,
      columns:[{label:'类别',prop:'name',weight:1,editProps:{as:'input'}},{label:'文件数',prop:'count',weight:1}],
      data:[{id:1,__editable:true,name:'资料',count:12},{id:2,__editable:true,name:'图片',count:8}],
      render:{
        rowStyle:({row})=>({background:row?'#ffffff':'#e5f5ef'}),
        renderColumn:({row,prop})=>row&&prop==='count'?{type:'link'}:null,
        onCellClick:({record,parent,label})=>show('格内子表 · '+parent.record.name+' · '+(record?.name??label))
      }
    }
  ]
}

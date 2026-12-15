// SVG 只在配置阶段由浏览器作为隔离图像解码，不把外部标记插入 DOM。
// 掩码只保留轮廓，普通、禁用和错误状态的颜色由同一个 GPU 着色器决定。
async function mask(svg){
  const bits=[]
  if(!svg)return bits
  const image=new Image()
  const url=URL.createObjectURL(new Blob([svg],{type:'image/svg+xml'}))
  try{
    image.src=url
    await image.decode()
    const canvas=document.createElement('canvas')
    canvas.width=canvas.height=32
    const ctx=canvas.getContext('2d')
    ctx.drawImage(image,0,0,32,32)
    const rgba=ctx.getImageData(0,0,32,32).data
    // 保留 SVG 边缘的部分透明像素，交给 GPU 按显示尺寸过滤。
    for(let i=3;i<rgba.length;i+=4)bits.push(rgba[i])
  }catch(error){console.warn('步进图标解析失败，使用内置箭头',error)}
  finally{URL.revokeObjectURL(url)}
  return bits
}

export async function tableLayout(sheet,options={},demo=false){
  const sample=demo?{
    stickyHeader:true,fixedLeft:[0],columnWidths:{0:94,1:210,2:136,3:170,4:185},
    columnAlignments:{0:{align:'center'},2:{align:'right'}},
    cellAlignments:[{row:3,col:1,align:'center',verticalAlign:'top'}],
    headerGroups:[
      {label:'任务信息',col:1,cols:3},{label:'计划安排',col:4,cols:4},
      {label:'日期区间',col:4,cols:2,level:1},{label:'执行状态',col:6,cols:2,level:1},
      {label:'任务分类',col:8,cols:3}
    ],
    headerHeights:{0:32,1:32,2:38},
    rowHeights:{0:46,1:54,3:62,5:84},gap:4,radius:5,padding:12,
    merges:[{row:3,col:0,rows:2},{row:6,col:0,rows:4,groupBy:[10]}],
    upSvg:'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2 11 8 4 14 11Z"/></svg>',
    downSvg:'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2 5 8 12 14 5Z"/></svg>'
  }:{}
  const {width,height,columnWidth,rowHeight,upSvg,downSvg,...settings}={...sample,...options}
  for(const [key,value] of Object.entries({width,height})){
    if(value!=null)sheet.style[key]=typeof value==='number'?value+'px':value
  }
  if(upSvg||downSvg){
    // 示例上下箭头完全镜像，共用一次光栅化结果，避免浏览器对两条斜边的舍入差异。
    const mirror=demo&&upSvg===sample.upSvg&&downSvg===sample.downSvg
    const up=await mask(upSvg)
    const down=mirror?up.map((_,i)=>up[(31-(i>>5))*32+(i&31)]):await mask(downSvg)
    settings.arrowAlpha=[up,down]
  }
  const pinned=!!(settings.fixedLeft?.length||settings.fixedRight?.length)
  const sticky=!!settings.stickyHeader
  const variable=!!(pinned||sticky||settings.headerGroups?.length||Object.keys(settings.headerHeights??{}).length||settings.merges?.length||Object.keys(settings.columnWidths??{}).length||Object.keys(settings.rowHeights??{}).length)
  if(settings.border===false)sheet.style.border='none'
  else{
    if(settings.borderColor)sheet.style.borderColor=settings.borderColor
    if(settings.borderWidth!=null)sheet.style.borderWidth=settings.borderWidth+'px'
  }
  if(settings.focusColor)sheet.style.setProperty('--focus',settings.focusColor)
  return {columnWidth,rowHeight,pinned,sticky,variable,json:JSON.stringify(settings)}
}

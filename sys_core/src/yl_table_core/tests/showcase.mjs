// 使用实际打包的模块和按钮 ID，避免页面改名后快捷入口静默失效。
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'

globalThis.document={}
globalThis.location={}
for(const [file,scene] of [['table','scroll'],['form','form'],['layout','layout']]){
  const html=readFileSync(new URL('../target/yl-'+file+'.html',import.meta.url),'utf8')
  const [markup,body]=html.split('<script type="module">')
  const script=body.split('</script>')[0]
  assert.ok(!script.includes('./scripts/'))
  const url=script.match(/import \{ sceneFor,setupPage,attachExamples \} from '([^']+)'/)[1]
  const {sceneFor,setupPage,attachExamples}=await import(url)
  const data=Object.fromEntries([...markup.matchAll(/data-(form|layout)="(1)"/g)].map(m=>m.slice(1)))
  const params=new URLSearchParams('backend=cpu')
  assert.equal(sceneFor(params,data),scene)
  assert.equal(sceneFor(new URLSearchParams('form=1'),{}),'form')
  const nodes=new Map([...markup.matchAll(/ id="([^"]+)"/g)].map(m=>[m[1],{focus(){}}]))
  function $(id){assert.ok(nodes.has(id),id);return nodes.get(id)}
  setupPage({$,params,scene,mobile:false,custom:false})
  assert.ok($('scene-'+scene).disabled)
  $('scene-layout').onclick()
  const next=new URLSearchParams(location.search)
  assert.equal(next.get('backend'),'cpu')
  assert.equal(sceneFor(next,data),'layout')

  let selected,totals
  const controls={commit:()=>true,select:(...args)=>selected=args,subtables:{toggle:()=>true}}
  const model=scene==='scroll'?null:{data_json:()=>'[{"id":2},{"id":1}]'}
  $('totalSide').onchange=()=>{}
  attachExamples({$,scene,controls,model,session:{},actions:{setSummaryValues:v=>totals=v}})
  if(!model){
    $('try-far').onclick()
    assert.deepEqual(selected,[9500,74])
    continue
  }
  $('try-number').onclick()
  assert.deepEqual(selected,[2,2])
  if(scene==='layout'){
    $('try-child').onclick()
    assert.deepEqual(selected,[2,1])
  }
  const source=$('summarySource')
  source.value='external'
  source.onchange()
  assert.equal(totals.columns.qty,'12,800')
  $('totalSide').value='left'
  $('totalSide').onchange()
  assert.equal(source.value,'internal')
  assert.equal(totals,null)
}
console.log('三个场景的入口、定位、合计切换通过')

import {chromium} from 'playwright';
import assert from 'node:assert/strict';
import {ready,importModel,ribbon,idle,saveOperation,state,closeDialogs,generate} from './test-ui.mjs';
const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||'/usr/bin/chromium',args:['--no-sandbox','--enable-unsafe-swiftshader']});let page;
try{
 page=await browser.newPage({viewport:{width:1440,height:1000}});const errors=[];page.on('pageerror',e=>errors.push(e.message));await page.addInitScript(()=>{const Original=Worker;window.Worker=class extends Original{constructor(...args){super(...args);this.addEventListener('message',({data})=>{if(data.error)window.lastGeometryError=data.error})}}});await page.goto(process.env.PWA_URL);await ready(page);await importModel(page,new URL('../examples/models/mount.stl',import.meta.url).pathname);await page.locator('[data-view=top]').click();
 await ribbon(page,'2.5D milling');assert.equal(await page.locator('#ribbon-commands button').filter({hasText:/^(Trace|Smooth pocket roughing)$/}).count(),0);
 async function point(p){return page.locator('#canvas').evaluate(async(canvas,p)=>{await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));const [x,y]=canvas.camViewport.projectWorld(p),r=canvas.getBoundingClientRect();return {x:r.left+x,y:r.top+y}},p)}
 await ribbon(page,'2.5D milling','2D contour (external)');await page.getByLabel('Edge selection',{exact:true}).selectOption('connected');await page.getByRole('button',{name:'Pick on model',exact:true}).click();
 let p=await point([5,20,0]);await page.mouse.move(p.x,p.y);await page.waitForFunction(()=>document.getElementById('canvas').dataset.hoverSelection==='true');await page.waitForFunction(()=>document.getElementById('canvas').camViewport.highlightItems?.some(i=>i.lines&&i.selection&&i.three?.object.material.depthTest===false));await page.mouse.click(p.x,p.y);await idle(page);assert.equal(await page.locator('#pick-finish').isEnabled(),true);
 p=await point([30,5,0]);await page.mouse.move(p.x,p.y);await page.waitForFunction(()=>document.getElementById('canvas').dataset.hoverSelection==='true');await page.mouse.click(p.x,p.y);await idle(page);await page.locator('#pick-finish').click();await page.locator('#operation-dialog').waitFor({state:'visible'});await page.locator('[data-tabs=operation] [data-tab=geometry]').click();const chain=await page.getByLabel('Boundary chain',{exact:true}).inputValue();assert.ok(chain.trim().split('\n').length>=3);await page.getByLabel('Tool tip offset above selected geometry · mm',{exact:true}).fill('0.5');await saveOperation(page);await generate(page);assert.equal((await state(page)).operations.at(-1).settings.height_offset,0.5);
 await ribbon(page,'2.5D milling','Planar finishing');await page.getByRole('button',{name:'Pick on model',exact:true}).click();p=await point([6,6,0]);await page.mouse.move(p.x,p.y);await page.waitForFunction(()=>document.getElementById('canvas').dataset.hoverSelection==='true');await page.mouse.click(p.x,p.y);await page.locator('#operation-dialog').waitFor({state:'visible'});await page.locator('[data-tabs=operation] [data-tab=geometry]').click();await page.getByLabel('Selected face is already rough-machined',{exact:true}).check();await page.getByLabel('Tool tip offset above selected geometry · mm',{exact:true}).fill('0');await saveOperation(page);await generate(page);const smooth=(await state(page)).operations.at(-1);assert.equal(smooth.strategy,'surface_smooth');assert.ok(smooth.settings.islands.length>=5);
 await ribbon(page,'Setup','Auto recognize');await page.locator('#status').filter({hasText:'Recognition complete'}).waitFor();await ribbon(page,'Inspect');await page.getByRole('checkbox',{name:'Inspect part features',exact:true}).check();assert.ok(await page.locator('.feature-tag:visible').count()>0);await ribbon(page,'2.5D milling','Chamfer milling');await page.getByLabel('Edge selection',{exact:true}).selectOption('connected');await page.getByRole('button',{name:'Pick on model',exact:true}).click();assert.equal(await page.locator('.feature-tag:visible').count(),0);for(const v of [[5,20,0],[30,5,0]]){p=await point(v);await page.mouse.move(p.x,p.y);await page.waitForFunction(()=>document.getElementById('canvas').dataset.hoverSelection==='true');await page.mouse.click(p.x,p.y);await idle(page)}await page.locator('#pick-finish').click();await page.locator('#operation-dialog').waitFor({state:'visible'});await page.locator('[data-tabs=operation] [data-tab=geometry]').click();assert.ok((await page.getByLabel('Edge chain',{exact:true}).inputValue()).trim().split('\n').length>=3);assert.equal(await page.getByLabel('Cutter side',{exact:true}).count(),0);assert.equal(await page.getByLabel('Geometric compensation',{exact:true}).isVisible(),true);await closeDialogs(page);
 await ribbon(page,'2.5D milling','Outside clearing');await page.locator('#operation-dialog').waitFor({state:'visible'});
 assert.equal(await page.getByLabel('Geometry selection',{exact:true}).inputValue(),'exterior');
 await page.getByRole('button',{name:'Pick on model',exact:true}).click();
 await page.locator('[data-view=front]').click();await idle(page);p=await point([20,5,-6]);
 await page.mouse.click(p.x,p.y);await page.locator('#operation-dialog').waitFor({state:'visible'});
 await page.locator('[data-tabs=operation] [data-tab=geometry]').click();
 assert.match(await page.getByLabel('Boundary chain',{exact:true}).inputValue(),/ -12(?:\n|$)/);
 await page.getByRole('button',{name:'Change selected geometry',exact:true}).click();
 await page.getByRole('button',{name:'Bottom view',exact:true}).click();await idle(page);p=await point([15,26,-12]);
 await page.mouse.click(p.x,p.y);await page.locator('#operation-dialog').waitFor({state:'visible'});
 await page.locator('[data-tabs=operation] [data-tab=geometry]').click();
 assert.match(await page.getByLabel('Boundary chain',{exact:true}).inputValue(),/ -12(?:\n|$)/);
 await page.getByLabel('Geometry selection',{exact:true}).selectOption('face');
 await page.getByRole('button',{name:'Change selected geometry',exact:true}).click();
 await page.locator('[data-view=top]').click();await idle(page);await page.locator('#selection-hint').filter({hasText:'roughing floor'}).waitFor();p=await point([15,26,0]);await page.mouse.move(p.x,p.y);await page.waitForFunction(()=>document.getElementById('canvas').dataset.hoverSelection==='true');await page.mouse.click(p.x,p.y);await page.locator('#operation-dialog').waitFor({state:'visible'});await saveOperation(page);const clearing=(await state(page)).operations.at(-1);assert.equal(clearing.strategy,'stock_rough');assert.equal(clearing.settings.outside_floor,true);assert.ok(clearing.settings.closed&&clearing.settings.path.length>=3);assert.equal(clearing.settings.height_offset,0);await generate(page);
 const model=[],n=48,levels=[[14,0],[4,0],[3,-1],[3,-6],[14,-6]];
 for(const [r,z] of levels)for(let i=0;i<n;i++){
  const a=2*Math.PI*i/n;model.push(`v ${r*Math.cos(a)} ${r*Math.sin(a)} ${z}`);
 }
 for(let row=0;row<levels.length;row++)for(let i=0;i<n;i++){
  const adjacent=(row+1)%levels.length,j=(i+1)%n;
  const [a,b,c,d]=[row*n+i,row*n+j,adjacent*n+i,adjacent*n+j].map(v=>v+1);
  model.push(`f ${a} ${b} ${d}`,`f ${a} ${d} ${c}`);
 }
 await importModel(page,{name:'chamfer-check.obj',mimeType:'text/plain',buffer:Buffer.from(model.join('\n'))});
 await page.locator('[data-view=top]').click();await ribbon(page,'2.5D milling','Chamfer milling');
 assert.equal(await page.getByLabel('Edge selection',{exact:true}).inputValue(),'face');
 const offset=(await state(page)).part.offset;
 await page.getByRole('button',{name:'Pick on model',exact:true}).click();
 p=await point([3.5+offset[0],offset[1],-.5+offset[2]]);
 await page.mouse.click(p.x,p.y);await page.locator('#operation-dialog').waitFor({state:'visible'});
 await page.locator('[data-tabs=operation] [data-tab=geometry]').click();
 assert.ok(Math.abs(Number(await page.getByLabel('Chamfer width · mm',{exact:true}).getAttribute('data-reference-value'))-1)<1e-6);
 assert.ok(Math.abs(Number(await page.getByLabel('Chamfer angle to face · °',{exact:true}).getAttribute('data-reference-value'))-45)<1e-6);
 assert.deepEqual(errors,[]);console.log('PASS: exterior and finishing picks, connected edges and measured chamfer-face geometry');
}catch(e){if(page){console.log('Finishing failure:',await page.locator('#status').textContent(),await page.evaluate(()=>window.lastGeometryError));await page.screenshot({path:'/tmp/cam-finishing-failure.png'})}throw e}finally{await browser.close()}

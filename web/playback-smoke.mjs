import {visibility} from './test-ui.mjs';
import {chromium} from 'playwright';
import assert from 'node:assert/strict';
import {ready,generate,editOperation,saveOperation,ribbon} from './test-ui.mjs';
const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||'/usr/bin/chromium',args:['--no-sandbox','--enable-unsafe-swiftshader']});
try{
 for(const [width,height,software] of [[390,844,false],[768,1024,false],[1440,900,false],[390,844,true]]){
  const context=await browser.newContext({viewport:{width,height},hasTouch:true});
  if(software)await context.addInitScript(()=>{const get=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=function(type,...args){return type==='webgl'?null:get.call(this,type,...args)}});
  const page=await context.newPage(),errors=[];await page.addInitScript(()=>{const Original=Worker;window.Worker=class extends Original{constructor(...args){super(...args);this.addEventListener('message',({data})=>{if(data.value?.moves)window.testGeneratedPath=data.value})}postMessage(message,transfer){if(window.fastStock&&message.action==='stock-preview'){window.stockTicks=(window.stockTicks||0)+1;const respond=()=>this.onmessage({data:{id:message.id,value:{reset:true,epoch:message.epoch,resolution:message.resolution,patches:[],vertices:new Float32Array(),summary:{resolution:[message.resolution,message.resolution],cell_size:[1,1],progress:message.progress}}}});if(window.stockDelay)setTimeout(respond,window.stockDelay);else queueMicrotask(respond);return}super.postMessage(message,transfer)}}});page.on('pageerror',e=>errors.push(e.message));
  await page.goto(process.env.PWA_URL||'http://127.0.0.1:8096');await ready(page);
  assert.equal(await page.locator('#play').isDisabled(),true,'Playback needs generated paths');assert.equal(await page.locator('#simulate').isDisabled(),true);assert.equal(await page.locator('#show-simulation').isDisabled(),true);assert.equal(await page.locator('#playback-detail').count(),0);
  await generate(page);await page.locator('.playback-dock > summary').click();
  await page.clock.install({time:new Date('2026-11-10T12:00:00Z')});
  await page.clock.pauseAt(new Date('2026-11-10T12:00:01Z'));
  const seconds=await page.evaluate(()=>window.testGeneratedPath.seconds);const advance=(milliseconds,speed=1)=>milliseconds/1000/seconds*100*speed;
  const progress=async()=>Number(await page.locator('#progress').inputValue());
  const seek=async value=>{await page.locator('#progress').evaluate((input,value)=>{input.value=String(value);input.dispatchEvent(new Event('input',{bubbles:true}))},value);await page.clock.runFor(32)};
  await page.locator('#play').click();
  assert.match(await page.locator('#play use').getAttribute('href'),/#ui-pause$/);await page.clock.runFor(500);
  assert.ok(Math.abs(await progress()-advance(500))<advance(40),`Playback should advance at normal frame rates, got ${await progress()}%, expected ${advance(500)}%, duration ${seconds}s`);
  await page.locator('#play').click();const paused=await progress();await page.clock.runFor(500);assert.equal(await progress(),paused);
  await page.locator('#play').click();assert.equal(await progress(),paused,'Resume must keep the paused position');await page.clock.runFor(300);assert.ok(await progress()>paused);
  await page.locator('#play').click();await page.locator('#playback-speed').selectOption('2');const speedStart=await progress();await page.locator('#play').click();await page.clock.runFor(300);assert.ok(Math.abs(await progress()-speedStart-advance(300,2))<advance(40,2),'2× speed must double playback progress');await page.locator('#play').click();await page.locator('#playback-speed').selectOption('0.5');const slowStart=await progress();await page.locator('#play').click();await page.clock.runFor(300);assert.ok(Math.abs(await progress()-slowStart-advance(300,.5))<advance(40,.5),'0.5× speed must halve playback progress');await page.locator('#playback-speed').selectOption('1');
  await seek(60.5);assert.equal(await page.locator('#play').getAttribute('aria-pressed'),'false');await page.clock.runFor(500);assert.equal(await progress(),60.5,'Scrubbing pauses at the requested fraction');
  await page.locator('#play').click();await page.clock.runFor(300);assert.ok(await progress()>60.5);
  // Pick two times inside the first Rust-supplied move. The cursor interpolates
  // even before a complete segment has been drawn, in GPU and software rendering.
  const firstMovePercent=await page.evaluate(()=>window.testGeneratedPath.moves[0].end_seconds/window.testGeneratedPath.seconds*100);assert.ok(firstMovePercent>0);await seek(firstMovePercent*.2);const first=await page.locator('#canvas').screenshot();await seek(firstMovePercent*.6);assert.notDeepEqual(await page.locator('#canvas').screenshot(),first,'The tool cursor must visibly move within a segment');
  await seek(99.5);await page.locator('#play').click();await page.clock.runFor(Math.ceil(seconds*5+100));assert.equal(await progress(),100);assert.equal(await page.locator('#play').textContent(),'Play paths');assert.match(await page.locator('#play use').getAttribute('href'),/#ui-play$/);
  await page.locator('#play').click();assert.equal(await progress(),0,'Replay restarts a completed preview');await page.clock.runFor(150);assert.ok(await progress()>0);
  await seek(40.5);await page.locator('#play').evaluate(button=>{button.click();button.click();button.click()});await page.clock.runFor(300);assert.ok(Math.abs(await progress()-40.5-advance(300))<advance(40),'Rapid toggles must leave only one animation loop');
  // Navigation and path visibility are presentation actions, not playback controls.
  const box=await page.locator('#canvas').boundingBox();await page.mouse.move(box.x+box.width*.5,box.y+box.height*.5);await page.mouse.down({button:'right'});await page.mouse.move(box.x+box.width*.5+20,box.y+box.height*.5+12);await page.mouse.up({button:'right'});await page.clock.runFor(150);assert.equal(await page.locator('#play').getAttribute('aria-pressed'),'true','Panning must not pause playback');
  await visibility(page,'show-paths',false);await page.clock.runFor(100);assert.equal(await page.locator('#play').getAttribute('aria-pressed'),'true');await visibility(page,'show-paths',true);
  await page.locator('#home-button').click();const left=await progress();await page.clock.runFor(500);assert.equal(await progress(),left,'Leaving the workspace stops playback');await page.locator('#resume-workspace').click();
  await page.locator('#play').click();await editOperation(page);await page.getByLabel('depth · mm',{exact:true}).fill('4');await saveOperation(page);assert.equal(await page.locator('#play').isDisabled(),true);assert.equal(await page.locator('#show-simulation').isDisabled(),true);assert.equal(await page.locator('#play').getAttribute('aria-pressed'),'false');
  const edited=await progress();await page.clock.runFor(500);assert.equal(await progress(),edited,'Edits invalidate paths and stop their animation');await generate(page);assert.equal(await page.locator('#play').isEnabled(),true);assert.equal(await page.locator('#show-simulation').isEnabled(),true);
  if(width===1440){
   const {rapidStart,duration}=await page.evaluate(()=>{
    const {moves,seconds}=window.testGeneratedPath;
    if(!moves.slice(1).every((m,i)=>m.from.every((axis,j)=>Math.abs(axis-moves[i].to[j])<1e-8)))throw Error('Generated moves are discontinuous');
    const rapid=moves.find((move,i)=>i>0&&move.rapid&&!moves[i-1].rapid&&move.end_seconds-move.start_seconds>.08);
    return {rapidStart:rapid.start_seconds,duration:seconds};
   });
   await seek((rapidStart-.02)/duration*100);
   await page.evaluate(()=>{window.fastStock=true;window.stockDelay=180});
   await page.locator('#show-simulation').check();await page.clock.runFor(240);
   await page.evaluate(()=>{
    const canvas=document.getElementById('canvas');
    window.renderedTimes=[Number(canvas.dataset.displayProgress)/100*window.testGeneratedPath.seconds];
    window.frameObserver=new MutationObserver(()=>window.renderedTimes.push(Number(canvas.dataset.displayProgress)/100*window.testGeneratedPath.seconds));
    window.frameObserver.observe(canvas,{attributes:true,attributeFilter:['data-display-progress']});
   });
   await page.locator('#play').click();await page.clock.runFor(1200);
   if(await page.locator('#play').getAttribute('aria-pressed')==='true')await page.locator('#play').click();
   const times=await page.evaluate(()=>{window.frameObserver.disconnect();window.stockDelay=0;return window.renderedTimes});
   assert.ok(times[0]<rapidStart&&times.at(-1)>rapidStart,`Playback did not cross ${rapidStart}s from ${times[0]}s to ${times.at(-1)}s`);
   const jump=Math.max(...times.slice(1).map((time,i)=>time-times[i]));
   assert.ok(jump<=.05,'A slow stock update skipped ahead by '+jump+' seconds');
   await page.locator('#show-simulation').uncheck();
  }
  // A cheap engine must be allowed to deliver faster than the former 10 FPS cap.
  await page.evaluate(()=>{window.fastStock=true;window.stockTicks=0});await visibility(page,'show-simulation',true);await seek(10);await page.locator('#play').click();await page.clock.runFor(1000);assert.ok(await page.evaluate(()=>window.stockTicks)>15,'Fast stock updates must follow animation frames rather than a fixed 100 ms timer');await page.locator('#play').click();
  await page.locator('#play').click();await page.clock.runFor(100);await ribbon(page,'Actions','Stock simulation');await page.locator('#simulation-off-menu').click();await page.clock.runFor(32);
  assert.equal(await page.locator('#show-simulation').evaluate(el=>el.checked),false);assert.equal(await page.locator('#play').getAttribute('aria-pressed'),'false');assert.equal(await page.locator('#canvas').getAttribute('data-stock-progress'),'');assert.equal(await page.locator('#save-stock').isDisabled(),true);assert.equal(await page.locator('#play').isEnabled(),true,'Exiting simulation retains generated paths');
  const stoppedTicks=await page.evaluate(()=>window.stockTicks),stoppedProgress=await progress();await page.clock.runFor(1000);assert.equal(await page.evaluate(()=>window.stockTicks),stoppedTicks,'Simulation off stops background stock requests');assert.equal(await progress(),stoppedProgress,'Simulation off stops playback');
  assert.deepEqual(errors,[]);console.log(`PASS: ${width}px ${software?'software':'WebGL'} playback, visible motion, pause/resume, scrub, completion/replay, single animation loop and invalidation`);await context.close();
 }
}finally{await browser.close()}

import {chromium} from 'playwright';import assert from 'node:assert/strict';import {ready,section,ribbon,closeDialogs,generate,saveOperation,importModel} from './test-ui.mjs';
const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||'/usr/bin/chromium',args:['--no-sandbox']});
try{for(const [width,height] of [[360,800],[390,844],[641,900],[768,1024],[1024,768],[1440,900]]){
 const context=await browser.newContext({viewport:{width,height}}),page=await context.newPage(),errors=[];page.on('pageerror',e=>errors.push(e.message));await page.goto(process.env.PWA_URL||'http://127.0.0.1:8081');await ready(page);assert.equal(await page.locator('.process-card').count(),9);await page.locator('#resume-workspace').click();
 const active=page.locator('#ribbon-tabs [aria-selected=true]');
 await active.focus();
 for(const [key,category] of [['ArrowRight','2d'],['End','inspect'],['ArrowRight','setup'],['ArrowLeft','inspect'],['Home','setup']]){
  await page.keyboard.press(key);
  assert.equal(await active.getAttribute('data-category'),category);
  assert.ok(await active.evaluate(el=>el===document.activeElement));
 }
 const file=page.locator('.file-menu > summary');assert.ok((await file.boundingBox()).x<80);assert.ok((await page.locator('#home-button').boundingBox()).x<180);await file.click();assert.equal(await page.locator('#save').isVisible(),true);await page.keyboard.press('Escape');assert.equal(await page.locator('#save').isVisible(),false);
 const canvas=await page.locator('#canvas').boundingBox();assert.ok(canvas.height>height*.45);if(width>=768)assert.ok(canvas.width>width*.45);if(width<700)assert.equal(await page.locator('#browser-panel').isVisible(),false);else assert.equal(await page.locator('#browser-panel').isVisible(),true);
 await section(page,'setup');assert.equal(await page.getByLabel('Stock X · mm',{exact:true}).isVisible(),true);assert.equal(await page.locator('#fit-stock').isVisible(),true);assert.equal(await page.getByLabel('Project name',{exact:true}).isVisible(),false);await closeDialogs(page);
 await ribbon(page,'2.5D milling','Pocket');assert.equal(await page.getByLabel('depth · mm',{exact:true}).isVisible(),true);assert.equal(await page.getByLabel('Cut feed override · mm/min',{exact:true}).isVisible(),false);await page.getByRole('tab',{name:'Feeds & speeds',exact:true}).click();assert.equal(await page.getByLabel('Cut feed override · mm/min',{exact:true}).isVisible(),true);await saveOperation(page);await generate(page);
 const playback=page.locator('.playback-dock > summary');
 await playback.focus();await page.keyboard.press('Enter');
 assert.equal(await page.locator('#play').isVisible(),true);
 for(const id of ['play','progress','playback-speed','playback-stock-settings','show-simulation','show-tool']){
  const box=await page.locator('#'+id).boundingBox();
  assert.ok(box&&box.x>=0&&box.x+box.width<=width&&box.y+box.height<=height,`${width}px: ${id} must fit in the viewport`);
 }
 await page.locator('#playback-stock-settings').click();
 assert.equal(await page.getByRole('group',{name:'Preview quality',exact:true}).isVisible(),true);
 assert.equal(await page.locator('#simulate').isEnabled(),true);
 await closeDialogs(page);
 await page.waitForFunction(()=>document.activeElement?.id==='playback-stock-settings');
 await page.screenshot({path:`/tmp/cam-layout-${width}.png`});
 if(width===390){
  assert.ok((await page.locator('.ribbon').boundingBox()).height<=95,'Phone commands must fit in a compact strip');
  const toggle=page.locator('#ribbon-toggle'),tabs=page.locator('#ribbon-tabs'),commands=page.locator('#ribbon-commands');
  for(const [w,h] of [[844,390],[740,360],[667,375]]){
   await page.setViewportSize({width:w,height:h});
   await page.waitForFunction(()=>document.getElementById('canvas').clientHeight>=85);
   assert.equal(await page.locator('#browser-panel').isVisible(),false,'Landscape phone must use the operations drawer');
   assert.ok((await page.locator('.ribbon').boundingBox()).height<=85);
   for(const id of ['play','progress','playback-speed','playback-stock-settings','show-simulation']){
    const b=await page.locator('#'+id).boundingBox();
    assert.ok(b&&b.x>=0&&b.x+b.width<=w+1&&b.y+b.height<=h, `${w}×${h}: ${id} must fit in landscape`);
   }
   await page.locator('#playback-stock-settings').click();
   assert.equal(await page.getByRole('group',{name:'Preview quality',exact:true}).isVisible(),true);
   await closeDialogs(page);
   await page.locator('#browser-toggle').click();
   assert.equal(await page.locator('#browser-panel').isVisible(),true);
   await page.locator('#browser-close').click();
   assert.equal(await page.locator('#browser-panel').isVisible(),false);
   const expanded=(await page.locator('#canvas').boundingBox()).height;
   await toggle.click();
   assert.equal(await toggle.getAttribute('aria-expanded'),'false');
   assert.equal(await commands.isVisible(),false);
   assert.ok((await page.locator('#canvas').boundingBox()).height>=expanded+40);
   await tabs.getByRole('tab',{name:'Setup',exact:true}).click();
   assert.equal(await toggle.getAttribute('aria-expanded'),'true');
   assert.equal(await commands.isVisible(),true);
  }
  await page.setViewportSize({width,height});
  assert.equal(await playback.isVisible(),true);
  assert.equal(await page.locator('#play').isEnabled(),true,'Rotation must not discard the generated path');
 }
 await playback.click();
 await section(page,'tools');assert.equal(await page.locator('#tool-library-dialog table').isVisible(),true);await section(page,'machines');assert.equal(await page.locator('#machine-table tr').count(),4);await closeDialogs(page);await page.setViewportSize({width:height,height:width});assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));await importModel(page,new URL('../examples/models/mount.stl',import.meta.url).pathname);await section(page,'setup');assert.equal(await page.locator('#fit-stock').isVisible(),true);assert.deepEqual(errors,[]);await context.close();
}console.log('PASS: unified ribbon/tree layout, isolated operation tabs, libraries, PC/tablet viewport space, phone drawer, orientation and no overflow at six screen sizes');}finally{await browser.close()}

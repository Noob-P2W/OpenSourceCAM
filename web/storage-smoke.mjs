import {chromium} from 'playwright';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {ready,workspace,section,state,editOperation,saveOperation,acceptNextConfirmation} from './test-ui.mjs';
const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||'/usr/bin/chromium',args:['--no-sandbox','--enable-unsafe-swiftshader']});
const original=readFileSync(new URL('../examples/tray.cam.json',import.meta.url),'utf8'),previous=JSON.stringify({...JSON.parse(original),name:'Previous migrated project'});
try{
 const context=await browser.newContext(),page=await context.newPage();await page.goto(process.env.PWA_URL);await page.locator('#status').filter({hasText:'Ready'}).waitFor();
 await page.evaluate(({original,previous})=>{localStorage.setItem('oc-project',original);localStorage.setItem('oc-backup',previous)},{original,previous});await page.reload();await page.locator('#status').filter({hasText:'Ready'}).waitFor();
 assert.deepEqual(await page.evaluate(async()=>{const db=await import('./storage.js');return[await db.readSnapshot(),await db.readSnapshot('previous'),localStorage.getItem('oc-project'),localStorage.getItem('oc-backup')]}),[original,previous,null,null]);
 await workspace(page);await editOperation(page);await page.getByLabel('depth · mm',{exact:true}).fill('4');await saveOperation(page);assert.equal((await state(page)).operations[0].depth,4);await page.locator('#saved').filter({hasText:'Autosaved on this device'}).waitFor();
 await page.reload();await page.locator('#status').filter({hasText:'Ready'}).waitFor();assert.equal((await state(page)).operations[0].depth,4);await section(page,'project');await page.getByText('Backup & recovery',{exact:true}).click();void acceptNextConfirmation(page);await page.locator('#recover').click();await page.locator('#status').filter({hasText:'Previous autosave restored'}).waitFor();assert.equal((await state(page)).operations[0].depth,3);await page.locator('#undo').click();await page.waitForFunction(async()=>JSON.parse(await (await import('./storage.js')).readSnapshot()).operations[0].depth===4);await context.close();
 // Independent tabs must not overwrite each other's edits or recovery history.
 // Seed a legacy IndexedDB row without a revision to cover an upgrade from
 // an already running installation.
 const shared=await browser.newContext({acceptDownloads:true});
 const first=await shared.newPage();await first.goto(process.env.PWA_URL);await first.locator('#status').filter({hasText:'Ready'}).waitFor();
 await first.evaluate(async data=>await new Promise((resolve,reject)=>{
  const open=indexedDB.open('opensourcecam-workspace',1);open.onerror=()=>reject(open.error);
  open.onsuccess=()=>{const db=open.result,tx=db.transaction('snapshots','readwrite');tx.oncomplete=()=>{db.close();resolve()};tx.onabort=()=>{db.close();reject(tx.error)};tx.objectStore('snapshots').put({data,savedAt:1},'current')};
 }),original);
 await first.reload();await first.locator('#status').filter({hasText:'Ready'}).waitFor();
 const stale=await shared.newPage();await stale.goto(process.env.PWA_URL);await stale.locator('#status').filter({hasText:'Ready'}).waitFor();
 await editOperation(first,0);await first.getByLabel('Operation name',{exact:true}).fill('Newer first-tab pocket');await saveOperation(first);await first.locator('#saved').filter({hasText:'Autosaved on this device'}).waitFor();
 const snapshots=page=>page.evaluate(async()=>{const db=await import('./storage.js');return[await db.readSnapshot(),await db.readSnapshot('previous')]});
 const baseline=await snapshots(first);
 assert.equal(JSON.parse(baseline[0]).operations[0].name,'Newer first-tab pocket');await first.close();
 for(const name of ['Stale tab profile edit','Stale tab profile second edit']){
  await editOperation(stale,1);await stale.getByLabel('Operation name',{exact:true}).fill(name);await saveOperation(stale);
  await stale.locator('#saved').filter({hasText:'Autosave conflict'}).waitFor();
  assert.deepEqual(await snapshots(stale),baseline);
 }
 // Conflicting edits stay in the local session and can be downloaded.
 await section(stale,'project');const download=stale.waitForEvent('download');await stale.locator('#save').click();
 const savedCopy=JSON.parse(readFileSync(await (await download).path(),'utf8'));
 assert.equal(savedCopy.operations[1].name,'Stale tab profile second edit');
 await shared.close();
 // Test transaction ordering and rollback independently of the CAM editor.
 const atomic=await browser.newContext(),a=await atomic.newPage();await a.goto(process.env.PWA_URL);await a.locator('#status').filter({hasText:'Ready'}).waitFor();
 const result=await a.evaluate(async()=>{
  const db=await import('./storage.js');await Promise.all(['A','B','C'].map(value=>db.saveWorkspace(JSON.stringify({value}))));const before=[await db.readSnapshot(),await db.readSnapshot('previous')];
  const put=IDBObjectStore.prototype.put;IDBObjectStore.prototype.put=function(...args){const request=put.apply(this,args);if(this.name==='snapshots'&&args[1]==='current')this.transaction.abort();return request};let rejected=false;
  try{await db.saveWorkspace(JSON.stringify({value:'Failed'}))}catch{rejected=true}finally{IDBObjectStore.prototype.put=put}
  const after=[await db.readSnapshot(),await db.readSnapshot('previous')];await db.saveWorkspace(JSON.stringify({value:'D'}));localStorage.setItem('oc-project','stale legacy project');const loaded=await db.loadWorkspace();
  return{before,after,rejected,current:await db.readSnapshot(),previous:await db.readSnapshot('previous'),loaded:loaded.data};
 });assert.deepEqual(result.before,['{"value":"C"}','{"value":"B"}']);assert.deepEqual(result.after,result.before);assert.equal(result.rejected,true);assert.equal(result.current,'{"value":"D"}');assert.equal(result.previous,'{"value":"C"}');assert.equal(result.loaded,result.current);await atomic.close();
 // Full/unavailable text storage must not disable IndexedDB autosave.
 const textFull=await browser.newContext();await textFull.addInitScript(()=>{Storage.prototype.setItem=function(){throw new DOMException('Full','QuotaExceededError')}});const f=await textFull.newPage();await f.goto(process.env.PWA_URL);await ready(f);await editOperation(f);await f.getByLabel('depth · mm',{exact:true}).fill('4');await saveOperation(f);await f.locator('#saved').filter({hasText:'Autosaved on this device'}).waitFor();await f.reload();await f.locator('#status').filter({hasText:'Ready'}).waitFor();assert.equal((await state(f)).operations[0].depth,4);await textFull.close();
 // A failed migration leaves both legacy snapshots intact and usable.
 const migration=await browser.newContext();await migration.addInitScript(({original,previous})=>{localStorage.setItem('oc-project',original);localStorage.setItem('oc-backup',previous);const put=IDBObjectStore.prototype.put;IDBObjectStore.prototype.put=function(...args){if(this.name==='snapshots')throw new DOMException('Full','QuotaExceededError');return put.apply(this,args)}},{original,previous});const m=await migration.newPage();await m.goto(process.env.PWA_URL);await m.locator('#status').filter({hasText:'Ready'}).waitFor();assert.equal(await m.locator('#resume-workspace').isVisible(),true);assert.match(await m.locator('#saved').textContent(),/Not saved/);assert.deepEqual(await m.evaluate(async()=>[localStorage.getItem('oc-project'),localStorage.getItem('oc-backup'),await (await import('./storage.js')).readSnapshot()]),[original,previous,null]);await migration.close();
 const corrupt=await browser.newContext();await corrupt.addInitScript(()=>localStorage.setItem('oc-project',''));const c=await corrupt.newPage();await c.goto(process.env.PWA_URL);await c.locator('#raw-backup').waitFor({state:'visible'});assert.equal(await c.evaluate(async()=>await (await import('./storage.js')).readSnapshot()),'');await corrupt.close();
 const unavailable=await browser.newContext();await unavailable.addInitScript(()=>{IDBFactory.prototype.open=function(){throw new DOMException('Unavailable','SecurityError')}});const u=await unavailable.newPage();await u.goto(process.env.PWA_URL);await u.locator('#status').filter({hasText:'Ready'}).waitFor();await u.locator('[data-process=milling]').click();await u.locator('#status').filter({hasText:'Milling workspace opened'}).waitFor();assert.match(await u.locator('#saved').textContent(),/Not saved/);await unavailable.close();
 console.log('PASS: legacy migration, edit/reload autosave, previous recovery/undo, cross-tab conflict protection and backup, ordered atomic snapshots, abort rollback/retry, text quota independence, failed migration preservation and unavailable IndexedDB');
}finally{await browser.close()}

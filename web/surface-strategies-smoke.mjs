import {chromium} from 'playwright';
import assert from 'node:assert/strict';
import {ready, importModel, planning, generate, state, editOperation, saveOperation, ribbon, idle} from './test-ui.mjs';

const browser=await chromium.launch({
 executablePath:process.env.CHROMIUM_PATH||'/usr/bin/chromium',
 args:['--no-sandbox','--enable-unsafe-swiftshader']
});
const page=await browser.newPage({viewport:{width:1366,height:900}});
const errors=[];
page.on('pageerror',e=>errors.push(e.message));
try {
 await page.goto(process.env.PWA_URL||'http://127.0.0.1:8098');
 await ready(page);
 await importModel(page,new URL('../examples/models/curved-surface.obj',import.meta.url).pathname);
 await planning(page,{fit:true,replace:true});
 const choice=page.locator('#plan-finish');
 assert.equal(await choice.inputValue(),'parallel_finish');
 await choice.selectOption('waterline_finish');
 assert.equal(await page.locator('#plan-angle').isVisible(),false);
 await choice.selectOption('cross_finish');
 // Invalid settings must remain editable, including inside collapsed options.
 for(const [id,value] of [['plan-angle','361'],['plan-top','-1'],['plan-backing',''],['plan-margin','10001']]){
  const field=page.locator('#'+id),original=await field.inputValue();
  await field.fill(value);
  await page.locator('#planning-options > summary').click();
  await page.locator('#surface').click();
  assert.ok(await field.evaluate(el=>el===document.activeElement&&el.getAttribute('aria-invalid')==='true'));
  assert.equal(await choice.inputValue(),'cross_finish');
  assert.equal(await page.locator('#planning-dialog .dialog-message').isVisible(),true);
  await field.fill(original);
  assert.equal(await page.locator('#planning-dialog .dialog-message').isVisible(),false);
 }
 await page.locator('#plan-angle').fill('32');
 await page.locator('#surface').click();
 await page.locator('#status').filter({hasText:'Operations planned'}).waitFor({timeout:60000});
 const job=await state(page);
 assert.deepEqual(job.operations.map(o=>o.strategy),['surface_rough','cross_finish']);
 assert.equal(job.operations[1].settings.surface_angle,32);
 await generate(page);
 await editOperation(page,1);
 const setting=key=>page.locator(`#editor [data-field-key="${key}"]`);
 const stock={axial_allowance:'0.08',radial_allowance:'0.1',step_down:'0.8'};
 await page.getByRole('tab',{name:'Passes',exact:true}).click();
 for(const [key,value] of Object.entries(stock))await setting(key).fill(value);
 await page.getByRole('tab',{name:'Operation',exact:true}).click();
 await page.getByLabel('Cycle',{exact:true}).selectOption('radial_finish');
 await idle(page);
 const passes=page.getByRole('tab',{name:'Passes',exact:true});
 await passes.click();
 const angle=page.locator('#editor').getByLabel('Pass angle · °',{exact:true});
 assert.equal(await angle.inputValue(),'32');
 await angle.fill('-361');
 await page.getByRole('tab',{name:'Operation',exact:true}).click();
 await page.locator('#save-operation').click();
 assert.equal(await passes.getAttribute('aria-selected'),'true');
 assert.ok(await angle.evaluate(el=>document.activeElement===el));
 assert.equal((await state(page)).operations[1].strategy,'cross_finish');
 await angle.fill('-15');
 await page.getByLabel('Pass direction',{exact:true}).selectOption('negative_x');
 await saveOperation(page);
 const radial=(await state(page)).operations[1];
 assert.equal(radial.strategy,'radial_finish');
 for(const [key,value] of Object.entries(stock))assert.equal(radial.settings[key],Number(value),key);
 assert.equal(radial.settings.surface_angle,-15);
 assert.equal(radial.settings.raster,'negative_x');
 assert.equal(radial.name,'Radial finishing');
 await generate(page);
 await page.setViewportSize({width:390,height:844});
 await ribbon(page,'3D milling','Waterline finishing');
 await passes.click();
 assert.equal(await angle.count(),0);
 await page.getByLabel('Maximum layer spacing · mm',{exact:true}).fill('0.45');
 await saveOperation(page);
 const wall=(await state(page)).operations[2];
 assert.equal(wall.strategy,'waterline_finish');
 assert.equal(wall.settings.surface_step,0.45);
 assert.ok(wall.model_link);
 await generate(page);
 await page.reload();
 await ready(page);
 assert.equal((await state(page)).operations[2].settings.surface_step,0.45);
 // A discarded draft for a new blank must not block planning on the fitted stock.
 await planning(page,{fit:true,replace:true});
 await page.locator('#replace-operations').uncheck();
 await page.locator('#surface').click();
 await page.locator('#planning-dialog .dialog-message').filter({hasText:'Replace existing operations'}).waitFor();
 await page.locator('#replace-operations').check();
 await page.locator('#plan-angle').fill('-999');
 await choice.selectOption('waterline_finish');
 await page.locator('#plan-top').fill('');
 await page.locator('#use-setup-stock').check();
 await page.locator('#surface').click();
 await page.locator('#status').filter({hasText:'Operations planned'}).waitFor({timeout:60000});
 assert.deepEqual((await state(page)).stock,job.stock);
 assert.deepEqual(errors,[]);
 console.log('PASS: crosshatch plan, radial editing, mobile waterline creation, path generation and persistence');
} catch(error) {
 console.error(await page.locator('#status').textContent(),errors);
 throw error;
} finally {
 await browser.close();
}

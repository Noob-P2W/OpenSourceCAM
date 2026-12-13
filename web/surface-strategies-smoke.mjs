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
 await page.locator('#plan-angle').fill('32');
 await page.locator('#surface').click();
 await page.locator('#status').filter({hasText:'Operations planned'}).waitFor({timeout:60000});
 const job=await state(page);
 assert.deepEqual(job.operations.map(o=>o.strategy),['surface_rough','cross_finish']);
 assert.equal(job.operations[1].settings.surface_angle,32);
 await generate(page);
 await editOperation(page,1);
 await page.getByLabel('Cycle',{exact:true}).selectOption('radial_finish');
 await idle(page);
 const passes=page.getByRole('tab',{name:'Passes',exact:true});
 await passes.click();
 const angle=page.locator('#editor').getByLabel('Pass angle · °',{exact:true});
 assert.equal(await angle.inputValue(),'32');
 await angle.fill('-15');
 await page.getByLabel('Pass direction',{exact:true}).selectOption('negative_x');
 await saveOperation(page);
 const radial=(await state(page)).operations[1];
 assert.equal(radial.strategy,'radial_finish');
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
 assert.deepEqual(errors,[]);
 console.log('PASS: crosshatch plan, radial editing, mobile waterline creation, path generation and persistence');
} catch(error) {
 console.error(await page.locator('#status').textContent(),errors);
 throw error;
} finally {
 await browser.close();
}

import {operationColor,attachHelp,managedField,inheritedField,installStaticHelp,motionOutputField} from './help.js';
import {confirmAction,bindContextMenu} from './dialogs.js';
// Responsive manufacturing shell. Geometry, placement and machining rules stay in Rust.
export const icon=(name,cls='icon')=>`<svg class="${cls}" aria-hidden="true"><use href="./assets/commands.svg#${name}"></use></svg>`;
const $=id=>document.getElementById(id),copy=value=>structuredClone(value);
const createId=()=>crypto.randomUUID?.()||Array.from(crypto.getRandomValues(new Uint32Array(4)),v=>v.toString(16).padStart(8,'0')).join('');
export function initShell(api){
 let prefs={simulationBudget:'auto',theme:'light',density:'compact',defaultView:'axo',grid:true,axes:true,rapids:true,autoFrame:true,autoGenerate:false,inspector:true,importUnits:'mm'};
 try{prefs={...prefs,...JSON.parse(localStorage.getItem('oc-preferences-v1')||'{}')}}catch{}
 if(!['axo','iso','top','front','right'].includes(prefs.defaultView))prefs.defaultView='axo';
 let category='setup',stockDraft=null,operationDraft=null,machineDraft=null,machineEditId=null,viseDraft=null,viseId=null,customMachines=[],toolContext='setup';
 try{customMachines=JSON.parse(localStorage.getItem('oc-machines-v1')||'[]');if(!Array.isArray(customMachines))customMachines=[]}catch{}
 const finishes=[
  ['parallel_finish','Parallel finishing','Follow accessible surfaces in one direction. Rotate the passes to suit the slope or grain.'],
  ['cross_finish','Crosshatch finishing','Run two perpendicular sets of passes to finish slopes that face different directions.'],
  ['radial_finish','Radial finishing','Sweep through the center of the model’s XY bounds. Passes are closest near the center and spread out toward the rim.'],
  ['waterline_finish','Waterline finishing','Follow steep walls and islands in closed contours at successive Z levels. Add a parallel pass for broad shallow areas.']
 ];
 const surfaceIds=['surface_rough',...finishes.map(([id])=>id)];
 const isSurface=id=>surfaceIds.includes(id);
 const isFinish=id=>isSurface(id)&&id!=='surface_rough';
 const usesAngle=id=>isFinish(id)&&id!=='waterline_finish';
 const finishSelect=$('plan-finish');
 for(const [id,label] of finishes)finishSelect.add(new Option(label,id));
 function showFinish(){
  const id=finishSelect.value;
  $('plan-angle').closest('label').hidden=!usesAngle(id);
  $('plan-finish-note').textContent=finishes.find(f=>f[0]===id)[2];
  $('planning-illustration').dataset.icon=id;
  paintIcons($('planning-dialog'));
 }
 finishSelect.onchange=showFinish;
 const definitions={setup:[['Job setup',[['box','Setup…',()=>openSetup('stock')],['vise','Workholding',()=>openSetup('workholding')]]],['Libraries',[['machine','Machines',()=>openMachines()],['library','Tools',()=>openTools()]]],['Geometry',[['import','Import model',()=>open('import-dialog')],['recognize','Auto recognize',()=>api.task(api.recognizeAll)]]]],
  '2d':[['Roughing',[['facing','Face milling',()=>newOperation('facing')],['pocket','2D pocket clearing',()=>newOperation('pocket')],['stock_rough','Outside clearing',()=>newOperation('stock_rough')],['slot','Slot milling',()=>newOperation('slot')]]],['Finishing',[['outside_profile','2D contour',()=>newOperation('outside_profile')],['surface_smooth','Planar finishing',()=>newOperation('surface_smooth')],['bore','Bore finishing',()=>newOperation('bore')],['chamfer','Chamfer milling',()=>newOperation('chamfer')]]],['Other',[['engrave','Contour engraving',()=>newOperation('engrave')],['generate','Stock plan…',()=>openPlanning('plan')]]]],
  '3d':[['Roughing',[['surface_rough','3D offset clearing',()=>newOperation('surface_rough')]]],
   ['Finishing',finishes.map(([id,label])=>[id,label,()=>newOperation(id)])],
   ['Model-based',[['generate','Rough + finish…',()=>openPlanning('surface')]]]],
  drilling:[['Hole making',[['drill_once','Drilling',()=>newOperation('drill_once')],['drill','Peck drilling',()=>newOperation('drill')]]],['Preparation',[['library','Choose drill',()=>openTools()]]]],
  actions:[['Calculate',[['generate','Generate paths',()=>click('generate')],['simulate','Stock simulation',()=>openSimulation()]]],['Output',[['post','Post / export',()=>openInspect()]]]],
  libraries:[['Local libraries',[['library','Tool library',()=>openTools()],['machine','Machine library',()=>openMachines()]]],['Setup',[['machine','Active machine',()=>open('active-machine-dialog')],['vise','Fixtures',()=>openSetup('workholding')]]]],
  inspect:[['View',[['axes','Axonometric',()=>api.viewport.setView('axo')],['axes','Isometric',()=>api.viewport.setView('iso')]]],['Inspect',[['recognize','Inspect part features',null],['warning','Issues',()=>api.showIssues()]]]]};
 const families=[['pocket','Pocket milling',['pocket','circular_pocket','area_rough']],['contour','2D contour',['outside_profile','inside_profile']],['roughing','Outside clearing',['stock_rough']],['facing','Face milling',['facing']],['slot','Slot milling',['slot']],['smoothing','Planar finishing',['surface_smooth']],['hole_milling','Hole milling',['bore','circular','thread']],['engrave','Contour engraving',['engrave']],['chamfer','Chamfer milling',['chamfer']],['drilling','Drilling',['drill_once','drill']],['3d','3D machining',surfaceIds]];
 const isDrilling=strategy=>strategy==='drill'||strategy==='drill_once';
 const curves=new Set(['slot','trace','engrave','chamfer']);
 const cycleLabels={area_rough:'Model region / islands',pocket:'Rectangular pocket',circular_pocket:'Circular pocket / hole clearing',inside_profile:'2D contour (internal)',outside_profile:'2D contour (external)',smooth_rough:'Trochoidal pocket milling',stock_rough:'Outside clearing',bore:'Bore finishing',circular:'Circular milling',thread:'Thread milling',drill:'Peck drilling',drill_once:'Drilling'};
 async function changeStrategy(id){await api.task(async()=>{const old=operationDraft.op,next=await api.call('operation-draft',{strategy:id});for(const key of ['enabled','tool_id','preset_id'])next[key]=old[key];
 if(!isSurface(id)||old.name!==api.catalog().strategies.find(s=>s.id===old.strategy)?.label)next.name=old.name;
 // The passes share the same target. Keep the requested stock and tool limits
 // even when moving between scanning and constant-Z finishing.
 if(isFinish(id)&&isFinish(old.strategy))for(const key of ['axial_allowance','radial_allowance','step_down','direction'])next.settings[key]=old.settings[key];
 if(usesAngle(id)&&usesAngle(old.strategy))for(const key of ['surface_angle','raster','surface_step','step_over_percent','path_tolerance'])next.settings[key]=old.settings[key];
 for(const key of ['feed','plunge','spindle_rpm','clearance','stock_clearance','rapid_lift','ramp_angle','ramp_feed','milling_mode'])next.settings[key]=old.settings[key];if(isDrilling(old.strategy)&&isDrilling(id))next.settings.retract=old.settings.retract;operationDraft.op=next;operationDraft.edgeMode=undefined;drawOperation();api.status('Cycle changed. Select its geometry and review cutting settings.')})}
 const machiningIds=new Set(['2d','3d','drilling','actions']);
 function click(id){$(id).click()}
 function paintIcons(root=document){root.querySelectorAll('[data-icon]').forEach(node=>node.innerHTML=icon(node.dataset.icon,'illustration'));installStaticHelp(root)}
 function tab(group,name){document.querySelectorAll(`[data-tabs="${group}"] [data-tab]`).forEach(b=>{b.setAttribute('aria-selected',String(b.dataset.tab===name));b.tabIndex=b.dataset.tab===name?0:-1});document.querySelectorAll(`[data-tab-panel^="${group}:"]`).forEach(panel=>panel.hidden=panel.dataset.tabPanel!==`${group}:${name}`)}
 function bindTabKeys(nav){
  nav.setAttribute('role','tablist');
  nav.onkeydown=event=>{
   if(!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;
   const buttons=[...nav.querySelectorAll('[role=tab]:not(:disabled)')];
   const index=buttons.indexOf(event.target);
   if(index<0)return;
   event.preventDefault();
   const next=event.key==='Home'?0:event.key==='End'?buttons.length-1:
    (index+(event.key==='ArrowRight'?1:-1)+buttons.length)%buttons.length;
   // Selecting a category rebuilds the ribbon. Focus the replacement tab.
   buttons[next].click();
   nav.querySelector('[aria-selected=true]')?.focus();
  };
 }
 bindTabKeys($('ribbon-tabs'));
 document.querySelectorAll('[data-tabs]').forEach(nav=>{
  bindTabKeys(nav);
  for(const button of nav.querySelectorAll('[data-tab]')){
   button.setAttribute('role','tab');
   button.onclick=()=>tab(nav.dataset.tabs,button.dataset.tab);
  }
 });
 function setBrowser(open){document.body.dataset.browser=String(open);$('browser-toggle').setAttribute('aria-expanded',String(open))}
 function open(id){api.cancelPicking?.();setBrowser(false);const dialog=$(id);dialog.querySelector('.library-notice')?.remove();dialog.querySelector('.dialog-message').hidden=true;for(const field of dialog.querySelectorAll('[aria-invalid=true]:not([data-dimension])'))field.removeAttribute('aria-invalid');if(!dialog.open)dialog.showModal();paintIcons(dialog)}
 function showFeatures(){setBrowser(true);$('feature-tree').open=true;$('feature-tree').scrollIntoView({block:'nearest'})}
 function close(id){if($(id)?.open)$(id).close()}
 function closeAll(){document.querySelectorAll('dialog[open]').forEach(dialog=>dialog.close())}
 document.querySelectorAll('[data-close]').forEach(button=>button.onclick=()=>api.task(async()=>close(button.dataset.close)));
 document.querySelectorAll('dialog').forEach(dialog=>dialog.addEventListener('cancel',event=>{if(api.busy()||api.dirty()){event.preventDefault();if(!api.busy())api.task(async()=>dialog.close())}}));
 const alert=document.createElement('aside');alert.className='workspace-alert';alert.hidden=true;alert.setAttribute('role','alert');const alertText=document.createElement('p'),dismiss=document.createElement('button');dismiss.textContent='Dismiss';dismiss.onclick=()=>alert.hidden=true;alert.append(alertText,dismiss);document.body.append(alert);
 document.addEventListener('cam-status',({detail})=>{alert.hidden=true;if(detail.error&&!detail.inIssues){const dialog=[...document.querySelectorAll('dialog[open]')].at(-1);if(dialog){const message=dialog.querySelector('.dialog-message');message.textContent=detail.text;message.hidden=false}else{const host=document.body.dataset.geometryPicking==='true' ? $('viewport-notice') : document.body;if(alert.parentElement!==host)host.append(alert);alertText.textContent=detail.text;alert.hidden=false}}});
 function applyPreferences(){
  const theme=prefs.theme==='system'?(matchMedia('(prefers-color-scheme:dark)').matches?'dark':'light'):prefs.theme;
  document.body.dataset.theme=theme==='dark'?'dark':'light';document.body.dataset.density=prefs.density;document.body.dataset.inspector=String(prefs.inspector);
  api.viewport.controls={...api.viewport.controls,dark:theme==='dark',grid:prefs.grid,axes:prefs.axes,rapids:prefs.rapids};api.viewport.scene=null;$('units').value=prefs.importUnits==='inch'?'inch':'mm';api.draw();
 }
 function localField(parent,label,object,key,type='number',choices){
  const wrap=document.createElement('label');wrap.textContent=label;const input=document.createElement(choices?'select':'input');input.setAttribute('aria-label',label);
  if(choices){for(const [value,name] of choices)input.add(new Option(name,value))}else{input.type=['optional','integer'].includes(type)?'number':type;if(input.type==='number'){input.step=type==='integer'?'1':'any';input.required=type!=='optional'}if(type==='optional')input.placeholder='Inherit from tool / setup'}
  if(type==='checkbox'){input.checked=!!object[key];wrap.className='inline-check'}else input.value=object[key]??'';
  const update=()=>{input.dataset.inherited=String(type==='optional'&&input.value==='');object[key]=type==='checkbox'?input.checked:choices&&type==='id'?(input.value===''?null:Number(input.value)):choices?input.value:type==='number'||type==='integer'?input.valueAsNumber:type==='optional'?(input.value===''?null:input.valueAsNumber):input.value;if(['tool_id','preset_id','spindle_rpm','feed','clearance','depth','axial_allowance'].includes(key)&&input.closest('#editor'))updateInheritance()};input.oninput=update;input.onchange=update;wrap.append(input);parent.append(wrap);input.dataset.fieldKey=key;attachHelp(input,key,label);return input;
 }
 function section(root,title){const box=document.createElement('section');box.className='form-section';const h=document.createElement('h3');h.textContent=title;box.append(h);const fields=document.createElement('div');fields.className='form-grid';box.append(fields);root.append(box);return fields}
 function triple(root,label,array,unit){const row=document.createElement('div');row.className='triple form-wide';for(let i=0;i<3;i++)localField(row,`${label} ${'XYZ'[i]}${unit?' · '+unit:''}`,array,i);root.append(row)}
 // Check the draft before task() temporarily disables controls and browser validation.
 function submit(root,fn){
  if(api.busy())return;
  for(const input of root.querySelectorAll('input,select,textarea')){
   if(root.id==='planning-dialog'&&input.closest('[hidden]'))continue;
   if(input.checkValidity())continue;
   const panel=input.closest('[data-tab-panel]');
   if(panel)tab(...panel.dataset.tabPanel.split(':'));
   for(let el=input.parentElement;el;el=el.parentElement)if(el.matches('details'))el.open=true;
   const name=input.getAttribute('aria-label')||input.labels?.[0]?.textContent.trim()||'value';
   const message=input.closest('dialog').querySelector('.dialog-message');
   const text='Enter a valid '+name+'. '+input.validationMessage;
   message.textContent=text;
   message.hidden=false;
   input.setAttribute('aria-invalid','true');
   input.addEventListener('input',()=>{
    input.removeAttribute('aria-invalid');
    if(message.textContent===text)message.hidden=true;
   },{once:true});
   input.focus({preventScroll:true});
   input.scrollIntoView({block:'center',inline:'nearest'});
   return;
  }
  return api.task(fn);
 }
 function names(){return api.catalog().processes}
 function processLabel(id){return names().find(p=>p.id===id)?.label||id}
 function postLabel(id){return api.catalog().posts?.find(p=>p.id===id)?.label||id}
 const ribbonToggle=$('ribbon-toggle');
 function setRibbonCollapsed(collapsed){
  document.body.dataset.ribbonCollapsed=String(collapsed);
  ribbonToggle.setAttribute('aria-expanded',String(!collapsed));
  ribbonToggle.title=collapsed?'Expand commands':'Collapse commands';
  ribbonToggle.setAttribute('aria-label',ribbonToggle.title);
 }
 ribbonToggle.onclick=()=>setRibbonCollapsed(document.body.dataset.ribbonCollapsed!=='true');
 function ribbon(){
  const tabs=$('ribbon-tabs'),scroll=tabs.scrollLeft,commandScroll=$('ribbon-commands').scrollLeft;
  const tabFocus=tabs.contains(document.activeElement)?document.activeElement.dataset.category:null;
  tabs.replaceChildren();
  for(const [id,label] of [['setup','Setup'],['2d','2.5D milling'],['3d','3D milling'],['drilling','Drilling'],['actions','Actions'],['libraries','Libraries'],['inspect','Inspect']]){
   const b=document.createElement('button');b.textContent=label;b.dataset.category=id;b.tabIndex=id===category?0:-1;b.setAttribute('role','tab');b.setAttribute('aria-selected',String(id===category));
   b.onclick=()=>{const changed=category!==id;category=id;setRibbonCollapsed(false);if(changed)$('ribbon-commands').scrollLeft=0;ribbon()};tabs.append(b);
  }
  tabs.scrollLeft=scroll;if(tabFocus)tabs.querySelector(`[data-category="${tabFocus}"]`)?.focus({preventScroll:true});
  const root=$('ribbon-commands');root.replaceChildren();for(const [title,commands] of definitions[category]){const group=document.createElement('div');group.className='command-group';for(const [image,label,action] of commands){if(label==='Inspect part features'){const wrap=document.createElement('label');wrap.className='ribbon-command inspection-toggle';const toggle=document.createElement('input');toggle.type='checkbox';toggle.checked=api.inspectionMode();toggle.disabled=api.busy()||!api.project()?.part;toggle.setAttribute('aria-label','Inspect part features');toggle.onchange=()=>api.toggleInspection(toggle.checked);wrap.insertAdjacentHTML('afterbegin',icon(image,'illustration'));const state=document.createElement('span');state.className='inspection-state';state.append(toggle,document.createTextNode('Part features'));wrap.append(state);group.append(wrap);continue}const button=document.createElement('button');button.className='ribbon-command';button.innerHTML=icon(image,'illustration');const text=document.createElement('span');text.textContent=label;button.append(text);if(label==='Issues'){button.setAttribute('aria-label','Issues');const count=api.issueCount();if(count){const badge=document.createElement('span');badge.className='issue-count';badge.textContent=count;button.append(badge)}}button.disabled=api.busy()||(machiningIds.has(category)&&api.project()?.process!=='milling');button.onclick=action;group.append(button)}const caption=document.createElement('span');caption.className='command-group-label';caption.textContent=title;group.append(caption);group.setAttribute('role','group');group.setAttribute('aria-label',title);root.append(group)}
  root.scrollLeft=commandScroll;
 }
 function rowIcon(button,id,text){button.replaceChildren();button.insertAdjacentHTML('afterbegin',icon(id));const label=document.createElement('span');label.textContent=text;button.append(label)}
 function render(){
  const p=api.project();if(!p)return;
  rowIcon($('tree-project'),'post',p.name);rowIcon($('tree-model'),'import',p.part?p.part.geometry.source_name:'Import workpiece…');const s=p.stock,kind=s.profile?.kind==='cylinder'?'round':'box';rowIcon($('tree-stock'),kind,`${kind==='round'?'Round stock':'Stock'} · ${s.width.toFixed(1)} × ${s.height.toFixed(1)} × ${s.thickness.toFixed(1)}`);rowIcon($('tree-machine'),'machine',p.machine?.name||'Choose machine');rowIcon($('tree-workholding'),'vise',`Fixtures & vises (${p.workspace.filter(m=>m.kind!=='machine').length})`);
  $('setup-state').textContent=api.presentation().setup_issue?'Needs fitting':'';$('tree-issue').hidden=!api.presentation().setup_issue;$('tree-issue').textContent=api.presentation().setup_issue||'';
  $('stock-summary').textContent=`Current stock envelope: ${s.width.toFixed(2)} × ${s.height.toFixed(2)} × ${s.thickness.toFixed(2)} mm. ${api.presentation().setup_issue||'Part and blank use the work coordinate system.'}`;
  const root=$('operations');root.closest('[role=tree]')?.setAttribute('aria-multiselectable','true');root.title='Ctrl/Command-click to toggle; Shift-click to select a range.';root.replaceChildren();p.operations.forEach((op,index)=>{const row=document.createElement('div');row.className='operation-row';const enabled=document.createElement('input');enabled.type='checkbox';enabled.checked=op.enabled;enabled.title='Operation enabled';enabled.setAttribute('aria-label',`Enable operation ${index+1}: ${op.name}`);enabled.onchange=()=>api.task(async()=>{op.enabled=enabled.checked;await api.changed();api.render()});const b=document.createElement('button');b.className='op'+(api.selectedOperations().has(index)?' selected':'');b.setAttribute('role','treeitem');b.setAttribute('aria-selected',String(api.selectedOperations().has(index)));b.insertAdjacentHTML('afterbegin',icon(op.strategy));const info=document.createElement('span');info.className='op-info';const title=document.createElement('span');title.className='op-title';title.textContent=`${index+1}. ${op.name}`;const meta=document.createElement('span');meta.className='op-meta';const tool=p.tool_library.tools.find(t=>t.id===(op.tool_id??p.active_tool));meta.textContent=`${tool?`T${tool.post.number}`:p.tool.name} · ${op.depth.toFixed(2)} mm${op.enabled?'':' · disabled'}`;info.append(title,meta);b.append(info);b.style.setProperty('--operation-color',operationColor(op.strategy));b.onclick=event=>{api.select(index,event);api.render()};row.onmouseenter=()=>{api.viewport.controls.hoveredOperation=index;api.draw()};row.onmouseleave=()=>{api.viewport.controls.hoveredOperation=null;api.draw()};b.ondblclick=()=>openOperation(index);bindContextMenu(b,()=>api.operationActions(index));const eye=document.createElement('input');eye.type='checkbox';eye.className='path-eye';eye.checked=!api.viewport.controls.hiddenOperations?.has(index);eye.title='Show this operation toolpath';eye.setAttribute('aria-label',`Show toolpath ${index+1}: ${op.name}`);eye.onchange=()=>{api.viewport.controls.hiddenOperations??=new Set();if(eye.checked)api.viewport.controls.hiddenOperations.delete(index);else api.viewport.controls.hiddenOperations.add(index);api.draw()};row.dataset.operationIndex=index;row.append(enabled,b,eye);if(p.operations.length>1)row.append(operationDragHandle(root,row,index));root.append(row)});
  $('count').textContent=p.operations.length;
  const op=p.operations[api.selected()],summary=$('selection-summary');summary.replaceChildren();if(op){summary.insertAdjacentHTML('beforeend',icon(op.strategy,'selection-image'));const name=document.createElement('div');name.className='selection-name';name.textContent=api.selectedOperations().size>1?`${api.selectedOperations().size} operations selected`:op.name;summary.append(name);const tag=document.createElement('span');tag.className='tag';tag.textContent=api.selectedOperations().size>1?([...api.selectedOperations()].every(i=>p.operations[i].enabled)?'All enabled':[...api.selectedOperations()].every(i=>!p.operations[i].enabled)?'All disabled':'Mixed enabled state'):op.enabled?'Enabled':'Disabled';summary.append(tag);const dl=document.createElement('dl');dl.className='property-list';for(const [label,value] of [[api.selectedOperations().size>1?'Active operation':'Step',`${api.selected()+1} of ${p.operations.length}`],[api.selectedOperations().size>1?'Active strategy':'Strategy',api.catalog().strategies?.find(s=>s.id===op.strategy)?.label||op.strategy],[api.selectedOperations().size>1?'Active depth':'Depth',`${op.depth.toFixed(2)} mm`],['Postprocessor',postLabel(p.post.processor)]]){const dt=document.createElement('dt'),dd=document.createElement('dd');dt.textContent=label;dd.textContent=value;dl.append(dt,dd)}summary.append(dl)}else{summary.insertAdjacentHTML('beforeend',icon('box','selection-image'));const title=document.createElement('div');title.className='selection-name';title.textContent='Setup 1';summary.append(title);const note=document.createElement('p');note.textContent='Define your stock, machine and workholding, then choose an operation from the ribbon.';summary.append(note)}$('edit-selected').hidden=!op;$('edit-selected').textContent=api.selectedOperations().size>1?'Edit active operation…':'Edit operation…';
  const repaired=p.part?.geometry.removed_degenerate_triangles||0;$('mesh-repair-note').hidden=!repaired;$('mesh-repair-note').textContent=`Import cleanup: removed ${repaired} zero-area triangles. This does not repair holes or certify a closed solid.`;
  let toolTree=$('tree-tools');if(!toolTree){toolTree=document.createElement('details');toolTree.id='tree-tools';$('workholding-branch').before(toolTree)}const expanded=toolTree.open;toolTree.replaceChildren();toolTree.open=expanded;const heading=document.createElement('summary');const usedIds=new Set(p.operations.filter(op=>op.enabled).map(op=>op.tool_id??p.active_tool).filter(id=>id!=null));const used=p.tool_library.tools.filter(tool=>usedIds.has(tool.id)&&!['holder','probe'].includes(tool.kind));if(!p.tool_library.tools.length&&p.operations.some(op=>op.enabled))used.push({...p.tool,id:null});heading.textContent=`Used tools (${used.length})`;toolTree.append(heading);bindContextMenu(heading,()=>[{label:'Open tool library',action:()=>openTools()}]);
  for(const tool of used){const row=document.createElement('div');row.className='component-row';const edit=document.createElement('button');edit.textContent=tool.name;edit.dataset.toolId=tool.id??'legacy';edit.onclick=()=>tool.id==null?openTools():editTool(tool.id);bindContextMenu(edit,()=>tool.id==null?[{label:'Edit tool',action:()=>openTools()}]:[{label:'Edit tool',action:()=>editTool(tool.id)},!['holder','probe'].includes(tool.kind)&&tool.uses.includes(p.process)&&{label:'Use tool',action:()=>useTool(tool)},{label:'Delete tool',action:()=>removeTool(tool)}]);row.append(edit);toolTree.append(row)}
  bindContextMenu($('tree-project'),()=>[{label:'Project properties',action:()=>click('project-properties')},{label:'Save project',action:()=>click('save')},{label:'Import model',action:()=>open('import-dialog')}]);$('tree-project').tabIndex=0;
  bindContextMenu(document.querySelector('.tree-setup>summary'),()=>[{label:'Edit setup',action:()=>openSetup('stock')},{label:'Configure workholding',action:()=>openSetup('workholding')}]);
  bindContextMenu($('tree-model'),()=>[{label:p.part?'Edit workpiece placement':'Import workpiece',action:()=>p.part?openSetup('stock'):open('import-dialog')},p.part&&{label:'Send to vise and clamp',disabled:!p.workspace.some(m=>m.kind==='vise'),action:()=>api.sendToVise()},p.part&&{label:'Replace workpiece',action:()=>{open('import-dialog');$('import-role').value='part'}},p.part&&{label:'Delete workpiece',action:()=>api.task(async()=>{if(await confirmAction({title:'Delete workpiece?',message:'Remove the workpiece and its linked operations? Stock, references and tooling are retained. You can undo this change.',accept:'Delete',destructive:true})){const next=copy(api.project());delete next.part;next.setup_face=null;next.operations=next.operations.filter(op=>!op.model_link);await api.edit({kind:'replace',project:next})}})}]);
  bindContextMenu($('tree-stock'),()=>[{label:'Edit stock',action:()=>openSetup('stock')}]);
  bindContextMenu($('tree-machine'),()=>[{label:'Edit active machine',action:()=>open('active-machine-dialog')},{label:'Choose machine',action:()=>openMachines()}]);
  bindContextMenu($('tree-workholding'),()=>[{label:'Configure workholding',action:()=>openSetup('workholding')},{label:'Import vise or fixture',action:()=>{open('import-dialog');$('import-role').value='vise'}}]);
  if(api.inspectionMode()){const data=api.inspection();summary.replaceChildren();const title=document.createElement('h3');title.textContent=data?.title||'Inspect part features';summary.append(title);if(data){const values=document.createElement('dl');values.className='property-list';for(const [key,value] of data.fields){const dt=document.createElement('dt'),dd=document.createElement('dd');dt.textContent=key;dd.textContent=String(value);values.append(dt,dd)}summary.append(values)}else{const hint=document.createElement('p');hint.textContent='Select a feature or surface on the part.';summary.append(hint)}$('edit-selected').hidden=true;document.querySelector('#inspector .context-heading h2').textContent='Feature inspection'}else document.querySelector('#inspector .context-heading h2').textContent='Selection';
  machineSummary();toolTable();machineTable();ribbon();paintIcons();
 }
 function openSetup(which='stock'){buildStockForm();tab('setup',which);open('setup-dialog')}
 function buildStockForm(){const p=api.project();const allowances=api.presentation().setup_allowances||[0,0];$('stock-margin').value=api.presentation().setup_margin??5;$('fit-top').value=allowances[0];$('fit-backing').value=allowances[1];stockDraft={fitOriginal:[Number($('stock-margin').value),...allowances],definition:copy(api.presentation().stock_definition||{kind:'rectangular',size:[p.stock.width,p.stock.height,p.stock.thickness],rotation:[0,0,0]}),rotation:copy(p.part?.rotation||[0,0,0]),offset:copy(p.part?.offset||[0,0,0]),oldOffset:copy(p.part?.offset||[0,0,0]),clearance:p.clearance};const root=$('stock-form');root.replaceChildren();let fields=section(root,'Blank geometry');const kind=localField(fields,'Stock shape',stockDraft.definition,'kind','text',[['rectangular','Rectangular block'],['cylinder','Round stock / cylinder']]);const dimensions=()=>{const old=fields.querySelector('[data-dimensions]');old?.remove();const box=document.createElement('div');box.className='triple form-wide';box.dataset.dimensions='true';if(stockDraft.definition.kind==='cylinder'){localField(box,'Stock diameter · mm',stockDraft.definition.size,0);localField(box,'Stock length · mm',stockDraft.definition.size,2)}else for(const [i,label] of ['Stock X · mm','Stock Y · mm','Stock Z · mm'].entries())localField(box,label,stockDraft.definition.size,i);fields.append(box)};kind.onchange=()=>{stockDraft.definition.kind=kind.value;dimensions()};dimensions();triple(fields,'Stock rotation',stockDraft.definition.rotation,'°');fields=section(root,'Part orientation & placement');if(p.part){triple(fields,'Part rotation',stockDraft.rotation,'°');triple(fields,'Part offset',stockDraft.offset,'mm');const note=document.createElement('p');note.className='note form-wide';note.textContent='Orientation rotates around the model center. Changing the viewing angle does not change machining orientation.';fields.append(note)}else{const note=document.createElement('p');note.textContent='Import a workpiece to orient and fit it.';fields.append(note)}fields=section(root,'Machining clearance');localField(fields,'Clearance · mm',stockDraft,'clearance')}
 function submitStock(fn){return submit($('stock-form').closest('[data-tab-panel]'),fn)}
 async function applyStock(fit){const requested=[Number($('stock-margin').value),Number($('fit-top').value),Number($('fit-backing').value)];fit=fit||requested.some((v,i)=>v!==stockDraft.fitOriginal[i]);const offset=stockDraft.offset.some((v,i)=>v!==stockDraft.oldOffset[i])?stockDraft.offset:null;await api.edit({kind:'configure_setup',definition:stockDraft.definition,rotation:stockDraft.rotation,offset,clearance:stockDraft.clearance,fit_margin:fit?Number($('stock-margin').value):null,fit_top:fit?Number($('fit-top').value):null,fit_backing:fit?Number($('fit-backing').value):null});buildStockForm();api.viewport.fit();api.status(fit?'Stock fitted using the selected shape and orientation.':'Setup updated. Rebuild model-linked operations after placement changes.')}
 $('apply-stock').onclick=()=>submitStock(()=>applyStock(false));$('fit-stock').onclick=()=>submitStock(()=>applyStock(true));$('center-part').onclick=()=>submitStock(async()=>{await applyStock(false);await api.edit({kind:'center_part'});buildStockForm();api.viewport.fit()});
 function machineSummary(){const p=api.project(),root=$('active-machine-summary');root.replaceChildren();const box=document.createElement('div');box.className='machine-properties';const title=document.createElement('h3');title.textContent=p.machine?.name||'No machine selected';box.append(title);for(const text of [`Postprocessor: ${postLabel(p.post.processor)}`,`Travel limits: ${p.machine?.enforce_limits?'enforced':'not enforced'} · tool reach: ${p.machine?.check_tool_reach?'checked':'not checked'}`]){const line=document.createElement('p');line.textContent=text;box.append(line)}root.append(box);$('setup-tools-summary').textContent=p.tool_library.tools.find(t=>t.id===p.active_tool)?.name||p.tool.name}
 function operationDragHandle(root,row,index){
  const handle=document.createElement('button');handle.type='button';handle.className='operation-drag';
  handle.textContent='⠿';handle.title='Drag to reorder · Alt+Up/Down on the operation';
  handle.setAttribute('aria-label',`Drag operation ${index+1} to reorder`);
  let target=null;
  handle.onpointerdown=event=>{
   if(event.button!==0||api.busy())return;
   event.preventDefault();handle.setPointerCapture(event.pointerId);row.classList.add('operation-dragging');
  };
  handle.onpointermove=event=>{
   if(!handle.hasPointerCapture(event.pointerId))return;
   target?.classList.remove('operation-drop');
   const hovered=document.elementFromPoint(event.clientX,event.clientY)?.closest('[data-operation-index]');
   target=hovered&&root.contains(hovered)&&hovered!==row?hovered:null;
   target?.classList.add('operation-drop');
  };
  handle.onpointerup=event=>{
   if(!handle.hasPointerCapture(event.pointerId))return;
   if(!target)return;
   const destination=Number(target.dataset.operationIndex);
   api.task(async()=>{
    await api.edit({kind:'move_operation',index,target:destination});api.select(destination);api.render();
   });
  };
  handle.onlostpointercapture=()=>{row.classList.remove('operation-dragging');target?.classList.remove('operation-drop');target=null};
  return handle;
 }
 function openPlanning(mode){$('planning-title').textContent=mode==='surface'?'3D roughing & finishing':'2.5D complete stock plan';$('planning-description').textContent=mode==='surface'?'Create linked operations for accessible upper surfaces. Interior features and undercuts may require another setup.':'Plan facing, supported cavities and outside clearing for supported prismatic geometry.';$('planning-illustration').dataset.icon=mode==='surface'?'surface_rough':'stock_rough';$('surface').hidden=mode!=='surface';$('plan').hidden=mode!=='plan';$('stock-plan-options').hidden=mode!=='plan';$('surface-plan-options').hidden=mode!=='surface';if(mode==='surface')showFinish();open('planning-dialog')}
 function operationFields(tabName){const root=document.createElement('section');root.dataset.tabPanel=`operation:${tabName}`;root.className='form-grid';$('editor').append(root);return root}
 async function newOperation(strategy){await api.task(async()=>{
 api.cancelPicking?.();
 if(isSurface(strategy)&&!api.project().part)throw Error('Import a closed workpiece before adding a 3D operation.');
 if((api.project().part||[...surfaceIds,'drill','drill_once'].includes(strategy))&&!api.project().tool_library.tools.length)await api.edit({kind:'initialize_tools'});
 const op=await api.call('operation-draft',{strategy});if(strategy==='pocket')op.settings.pocket_pattern='offset';op.settings.milling_mode='optimized';if(!['drill','drill_once'].includes(strategy))op.settings.rapid_lift='automatic';operationDraft={index:null,expected:null,op};
 if(api.project().part&&strategy==='facing'){await selectOperationGeometry();return;}
 const bound=await api.geometryDraft(strategy);if(bound){operationDraft.op={...bound,enabled:op.enabled};if(strategy==='pocket')operationDraft.op.settings.pocket_pattern='offset'}
 operationDraft.op.settings.milling_mode='optimized';operationDraft.op.settings.rapid_lift=op.settings.rapid_lift;drawOperation();if(bound)tab('operation','tool');open('operation-dialog');
 })}
 async function selectOperationGeometry(){const draft=operationDraft;
 const mode=draft.edgeMode??'boundary';
 await api.pickOperation(draft.op.strategy,async geometry=>{if(operationDraft!==draft)return;if(draft.op.name===api.catalog().strategies.find(s=>s.id===draft.op.strategy)?.label)draft.op.name=geometry.name;for(const key of ['strategy','x','y','width','height','depth','model_link']){if(key==='depth'&&draft.op.strategy==='chamfer'&&!geometry.settings.chamfer_angle)continue;draft.op[key]=geometry[key]}if(draft.op.settings.chamfer_auto_depth&&!geometry.settings.chamfer_auto_depth)draft.op.settings.chamfer_angle=null;for(const key of ['start_depth','machining_face','path','closed','outside','outside_floor','trace_offset','height_offset','islands','clearing_boundary','pocket_pattern','chamfer_width','chamfer_angle','chamfer_auto_depth']){if(['clearing_boundary','pocket_pattern','chamfer_width','chamfer_angle'].includes(key)&&geometry.settings[key]==null)continue;if(key==='height_offset'&&draft.op.settings.height_offset!=null)continue;draft.op.settings[key]=geometry.settings[key]}if(draft.op.strategy==='pocket'&&geometry.settings.path?.length&&draft.op.settings.entry==='helix')draft.op.settings.entry='ramp';drawOperation();if(draft.op.strategy!=='facing')tab('operation','tool');open('operation-dialog')},mode)}
 function resumeOperation(){if(operationDraft){drawOperation();open('operation-dialog')}}
 function openOperation(index=api.selected()){const op=api.project().operations[index];if(!op)return;api.select(index);operationDraft={index,expected:copy(op),op:copy(op)};drawOperation();open('operation-dialog')}
 function drawOperation(){const p=api.project(),op=operationDraft.op,isChain=['surface_smooth','area_rough'].includes(op.strategy)||(['stock_rough','pocket'].includes(op.strategy)&&op.settings.path?.length>0)||curves.has(op.strategy)||(['inside_profile','outside_profile'].includes(op.strategy)&&op.settings.path?.length>0);$('editor').replaceChildren();$('operation-settings').replaceChildren();let root=operationFields('geometry');
 const descriptions={engrave:'Cut fixed-depth V-grooves along selected contours. This follows the chosen chain; it does not fill variable-width text with a medial-axis V-carving strategy.',area_rough:'Clear successive depth levels with linked offset contours. Stock boundary clears the surrounding blank; Selected face boundary confines cuts to that face. Recalculate raised model boundaries at each level; holes below the cut plane do not become protected islands. Retract between disconnected regions. Cutter engagement is not held constant.',facing:'Prepare the top of the blank down to the highest model surface. Facing must leave the target model intact.',pocket:'Clear a selected rectangular pocket at successive depths, with cutter-radius compensation on its walls.',inside_profile:'Follow the inside of a rectangle or planar boundary chain. For open chains, Inside selects the left side of the selected chain.',outside_profile:'Follow the outside of a rectangle or planar boundary chain. For open chains, Outside selects the right side of the selected chain.',stock_rough:'Clear around a selected exterior wall, underside, or closed boundary chain. Use Horizontal floor to rough down to an upward-facing surface while preserving raised features.',surface_smooth:'Finish a selected horizontal face at its measured height. Zero offset touches that face; positive offset keeps the tool above it. Raised model geometry limits cutter access.',surface_rough:'Remove bulk stock from the top down in constant-Z offset contours. Stay down between connected regions and retract between disconnected areas. Conventional offset clearing; tool engagement is not held constant.',drill:'Drill a selected hole in pecks, fully retracting to the R plane to clear chips.',drill_once:'Feed continuously to the drill-tip depth, then retract to clearance.'};
 Object.assign(descriptions,{circular_pocket:'Clear a solid circular pocket or hole with concentric passes. Choose Helix entry for helical hole clearing; use Bore finishing for a previously opened hole. Pocket shape is selected here or from the picked feature.',smooth_rough:'Clear a rectangular region with smooth trochoidal loops, then finish its boundary. This cycle requires at least two cutter diameters of space; it does not guarantee constant tool engagement.',slot:'Follow the slot centerline at successive depths. Choose a cutter matching the slot width; pick a rectangular feature or enter the centerline.',trace:'Follow an edge chain. Offset cutter from wall keeps the cutter on the selected side of a flat wall; turn it off only for an intentional tool-center trace. Varying-Z centerlines remain supported.',bore:'Finish a previously cleared cylindrical or inward-tapered bore with a continuous helix.',circular:'Finish an already cleared circular wall with a separate circle at each depth.',thread:'Cut a cylindrical internal or external thread with a matching-pitch thread mill. The bore or surrounding boss stock must already be cleared. Stock simulation cannot represent thread grooves.',engrave:'Follow a chain with a V cutter at the specified tip penetration to form a V groove.',chamfer:'Follow a flat edge chain with a chamfer cutter. Tip penetration and the measured cutter angle determine the chamfer size.'});
 for(const [id,,description] of finishes)descriptions[id]=description+' Requires 3D offset clearing to the same depth first.';
 const operationHelp=document.createElement('aside');operationHelp.className='operation-help form-wide';operationHelp.innerHTML=icon(op.strategy,'illustration');const explanation=document.createElement('p');explanation.textContent=descriptions[op.strategy]||'';operationHelp.append(explanation);root.append(operationHelp);if(['engrave','chamfer'].includes(op.strategy)){const width=document.createElement('p');width.dataset.vWidth='true';width.className='note form-wide';root.append(width)}
 if(!isSurface(op.strategy)&&p.part){
 const select=document.createElement('button');select.className='primary';select.innerHTML=icon('recognize');const text=document.createElement('span');text.textContent=op.model_link&&(op.strategy!=='stock_rough'||isChain)?'Change selected geometry':'Pick on model';select.append(text);select.onclick=()=>api.task(selectOperationGeometry);select.dataset.fieldKey='pick_geometry';root.append(select);
 const note=document.createElement('p');note.className='info-note form-wide';note.textContent=op.model_link?'Geometry selected. Choose the cutter in Tool, review passes, then Save.':'Pick the target directly on the model, or enter coordinates below. No separate recognition is required.';root.append(note);
 }
 if(op.strategy==='stock_rough'&&p.part){
  operationDraft.edgeMode??=op.settings.outside_floor?'face':isChain?'boundary':'exterior';
  localField(root,'Geometry selection',operationDraft,'edgeMode','text',[['exterior','Exterior wall or underside'],['face','Horizontal floor'],['boundary','Boundary chain']]);
 }else if(op.strategy==='chamfer'&&p.part){
  operationDraft.edgeMode??=op.settings.chamfer_auto_depth||!op.settings.path?.length?'face':'boundary';
  localField(root,'Edge selection',operationDraft,'edgeMode','text',[['face','Chamfer face'],['boundary','Boundary chain'],['connected','Connected edges'],['single','Single edge']]);
 }else if(['inside_profile','outside_profile','engrave'].includes(op.strategy)){operationDraft.edgeMode??='boundary';localField(root,'Edge selection',operationDraft,'edgeMode','text',[['boundary','Boundary chain'],['connected','Connected edges'],['single','Single edge']])}if(op.strategy==='surface_smooth')localField(root,'Selected face is already rough-machined',op.settings,'precleared','checkbox');if(['inside_profile','outside_profile'].includes(op.strategy)&&isChain)localField(root,'Contour stock is already rough-machined',op.settings,'precleared','checkbox');if(['chamfer','engrave','trace'].includes(op.strategy))localField(root,'Selected edges are exposed by previous machining',op.settings,'precleared','checkbox');if(op.strategy==='chamfer'){const width=localField(root,'Chamfer width · mm',op.settings,'chamfer_width','optional');if(op.settings.chamfer_auto_depth)managedField(width,op.settings.chamfer_width);const angle=localField(root,'Chamfer angle to face · °',op.settings,'chamfer_angle','optional');if(op.model_link&&op.settings.chamfer_angle)managedField(angle,op.settings.chamfer_angle,'°');const side=localField(root,'Geometric compensation',{},'side','text',[['outside','Outside boundary / right of open chain'],['inside','Inside boundary / left of open chain']]);side.value=op.settings.outside?'outside':'inside';side.disabled=op.settings.chamfer_auto_depth;side.onchange=()=>op.settings.outside=side.value==='outside'}
localField(root,'Operation name',op,'name','text');localField(root,'Enabled',op,'enabled','checkbox');const family=families.find(f=>f[2].includes(op.strategy))||[op.strategy,op.strategy==='trace'?'Trace (saved operation)':'Legacy roughing',[op.strategy]];const kind=localField(root,'Operation',{},'family','text',[...families,...(families.includes(family)?[]:[family])].map(f=>[f[0],f[1]]));kind.value=family[0];kind.onchange=()=>changeStrategy(families.find(f=>f[0]===kind.value)?.[2][0]||op.strategy);if(family[2].length>1){const cycle=localField(root,family[0]==='pocket'?'Pocket shape':'Cycle',op,'strategy','text',family[2].map(id=>[id,id==='pocket'&&isChain?'Selected pocket region':cycleLabels[id]||api.catalog().strategies.find(s=>s.id===id)?.label||id]));cycle.oninput=null;cycle.onchange=()=>changeStrategy(cycle.value)}
 const drilling=isDrilling(op.strategy);if(!['facing',...surfaceIds,'surface_smooth','area_rough','trace','engrave','chamfer'].includes(op.strategy)&&!isChain){const top=localField(root,'Top depth below stock · mm',op.settings,'start_depth','optional');if(op.model_link)managedField(top,op.settings.start_depth??0);}if(isChain&&['inside_profile','outside_profile','stock_rough','surface_smooth','area_rough','pocket'].includes(op.strategy)){if(op.settings.height_offset==null)op.settings.height_offset=-op.depth;localField(root,'Tool tip offset above selected geometry · mm',op.settings,'height_offset','number')}for(const key of isChain?[...(['inside_profile','outside_profile','stock_rough','surface_smooth','area_rough','pocket'].includes(op.strategy)?[]:['depth']),...(op.strategy==='slot'?['height']:[])]:drilling?['x','y','depth']:['x','y','width',...(['circular_pocket','bore','circular','thread'].includes(op.strategy)?[]:['height']),'depth']){const label=isChain?(key==='height'?'Slot width · mm':'Tip penetration / depth · mm'):drilling?(key==='depth'?'Drill tip depth · mm':`Hole center ${key.toUpperCase()} · mm`):`${key} · mm`;const input=localField(root,label,op,key);if(key==='depth'&&op.settings.chamfer_auto_depth)managedField(input,op.depth);if(op.model_link&&!(isChain&&op.strategy!=='slot'&&key==='depth'))managedField(input,op[key])}if(drilling){const note=document.createElement('p');note.className='info-note form-wide';note.textContent=op.strategy==='drill_once'?'Standard drilling: rapid in air to the R plane, feed to the specified drill-tip depth, then retract to clearance.':'Full-retract peck drilling: feed each peck, retract to R for chip clearing, then re-enter above the previously drilled bottom.';root.append(note)}if(op.model_link){const note=document.createElement('p');note.className='info-note form-wide';note.textContent='Geometry is linked to the workpiece. Cutting overrides remain editable; rebuild after orientation or placement changes.';root.append(note);const unlink=document.createElement('button');unlink.textContent='Unlink geometry for manual editing';unlink.onclick=async()=>{if(await confirmAction({title:'Unlink operation geometry?',message:'Convert this operation to manually defined geometry? It will no longer follow changes to the imported workpiece.',accept:'Unlink geometry',destructive:true})){op.model_link=null;drawOperation()}};if(!isSurface(op.strategy))root.append(unlink)}
  if(['inside_profile','outside_profile'].includes(op.strategy)){const mode=document.createElement('button');mode.textContent=isChain?'Use numeric rectangle':'Use numeric edge chain';mode.onclick=()=>{op.model_link=null;op.settings.path=isChain?[]:[[op.x,op.y,0],[op.x+op.width,op.y,0]];op.settings.start_depth=null;drawOperation()};root.append(mode)}
  if(isChain){const chainLabel=op.settings.outside_floor?'Roughing floor boundary':['inside_profile','outside_profile','stock_rough','surface_smooth','area_rough','pocket'].includes(op.strategy)?'Boundary chain':op.strategy==='chamfer'?'Edge chain':op.strategy==='slot'?'Slot centerline':'Tool-center chain';const label=document.createElement('label');label.className='form-wide';label.textContent=chainLabel+' · X Y Z · one point per line';const chain=document.createElement('textarea');chain.rows=5;chain.setAttribute('aria-label',chainLabel);chain.value=(op.settings.path||[]).map(p=>p.join(' ')).join('\n');chain.placeholder=`${op.x} ${op.y} 0\n${op.x+op.width} ${op.y} 0`;chain.readOnly=!!op.model_link;chain.oninput=()=>{const rows=chain.value.trim().split(/\n/).filter(Boolean).map(row=>row.trim().split(/[ ,]+/).map(Number));const valid=rows.every(row=>row.length===3&&row.every(Number.isFinite));chain.setCustomValidity(valid?'':'Enter three finite coordinates per line');if(valid)op.settings.path=rows};label.append(chain);root.append(label);if(!['surface_smooth','area_rough','pocket'].includes(op.strategy)){const closed=localField(root,'Closed chain',op.settings,'closed','checkbox');closed.disabled=!!op.model_link;}const note=document.createElement('p');note.className='note form-wide';note.textContent=op.settings.outside_floor?'The face sets the bottom Z. A positive tool-tip offset or axial allowance leaves stock above it.':op.strategy==='area_rough'?'Clear from stock top in offset contours to the selected face plus tool-tip offset and axial allowance. Raised model boundaries are recalculated at each depth.':op.strategy==='surface_smooth'?'The face is finished at its measured height plus the tool-tip offset. Islands are excluded.':['inside_profile','outside_profile'].includes(op.strategy)?'Zero tool-tip offset follows the selected edge height. Positive values lift the tip above it; negative values deliberately cut deeper.':op.strategy==='stock_rough'?'The selected chain sets the bottom Z. Outside clearing retains the area inside the chain.':'The selected edge supplies the reference height; tip penetration is measured below it.';root.append(note);if(['surface_smooth','area_rough'].includes(op.strategy)&&!op.settings.path?.length){for(const key of ['x','y','width','height',...(op.strategy==='area_rough'?['depth']:[])])localField(root,`${key} · mm`,op,key)}else if(!op.settings.path?.length){for(const [key,text]of [['x','Start X · mm'],['y','Start Y · mm'],['width','Straight chain length · mm']])localField(root,text,op,key)}}
  if(['bore','circular','thread'].includes(op.strategy)){const side=localField(root,'Circular surface',op.settings,'outside','text',[['false','Internal bore'],['true','External boss']]);side.value=String(!!op.settings.outside);side.onchange=()=>{op.settings.outside=side.value==='true';if(op.settings.outside)op.settings.taper_angle=null;drawOperation()};localField(root,op.settings.outside?'Externally pre-cleared surrounding stock':'Externally pre-cleared bore',op.settings,'precleared','checkbox');if(op.strategy==='thread'){localField(root,'Thread pitch · mm',op.settings,'pitch','optional');localField(root,'Radial thread depth · mm',op.settings,'thread_depth','optional')}else if(op.strategy==='bore'&&!op.settings.outside)localField(root,'Inward wall taper · degrees',op.settings,'taper_angle','optional')}
  root=operationFields('tool');const kinds=operationKinds(op.strategy);const tools=p.tool_library.tools.filter(t=>t.id===op.tool_id||(t.uses.includes(p.process)&&kinds.includes(t.kind)&&!toolIssue(t)));const choose=localField(root,'Operation tool',op,'tool_id','id',[['','Use setup default'],...tools.map(t=>[String(t.id),`T${t.post.number} · ${t.name}`])]);const preset=document.createElement('div');preset.className='form-wide';root.append(preset);const presetFields=()=>{preset.replaceChildren();const tool=tools.find(t=>t.id===(op.tool_id??p.active_tool));if(tool)localField(preset,'Operation preset',op,'preset_id','id',[['','Tool default preset'],...tool.presets.map(v=>[String(v.id),v.name])]);else{const note=document.createElement('p');note.textContent=`Legacy tool: ${p.tool.name}`;preset.append(note)}};choose.onchange=()=>{op.tool_id=choose.value===''?null:Number(choose.value);op.preset_id=null;presetFields();updateInheritance()};presetFields();const library=document.createElement('button');library.textContent='Choose from tool library…';library.onclick=()=>openTools('operation');root.append(library);
  root=operationFields('passes');
  if(isSurface(op.strategy)){
   const settings=op.settings;
   if(usesAngle(op.strategy)){
    const angle=localField(root,'Pass angle · °',settings,'surface_angle','optional');
    angle.min=-360;angle.max=360;
    localField(root,'Pass direction',settings,'raster','text',[['bidirectional','Alternate'],['positive_x','Forward'],['negative_x','Reverse']]);
   }else{
    localField(root,'Milling direction',settings,'milling_mode','text',[['climb','Climb milling'],['conventional','Conventional milling'],['optimized','Optimized']]);
   }
   if(op.strategy==='waterline_finish'){
    localField(root,'Maximum layer spacing · mm',settings,'surface_step','optional');
    localField(root,'Maximum ramp angle · °',settings,'ramp_angle','optional');
    localField(root,'Ramp feed override · mm/min',settings,'ramp_feed','optional');
   }else localField(root,'Stepover · %',settings,'step_over_percent','optional');
   localField(root,'Step down · mm',settings,'step_down','optional');
   localField(root,'Radial stock to leave · mm',settings,'radial_allowance');
   localField(root,'Axial stock to leave · mm',settings,'axial_allowance');
   if(settings.spring_passes)localField(root,'Unsupported spring passes (set to zero)',settings,'spring_passes','integer');
   if(settings.finish_feed!=null)localField(root,'Unsupported finish feed (clear)',settings,'finish_feed','optional');
   const note=document.createElement('p');note.className='info-note form-wide';
   note.textContent=op.strategy==='waterline_finish'?'Layer spacing is capped at tool step down. When direct entry cannot be verified, the tool ramps down along the contour.':usesAngle(op.strategy)?'Angle is measured counterclockwise from work X. Stepover is capped at 50% of tool diameter. Step down limits direct entry after roughing.':'The grid protects raised surfaces at each step down. Leave stock for a finishing pass.';
   root.append(note);
  }else if(drilling){if(op.settings.radial_allowance||op.settings.axial_allowance||op.settings.spring_passes){for(const [key,label]of [['radial_allowance','Inherited radial allowance (set to zero)'],['axial_allowance','Inherited axial allowance (set to zero)'],['spring_passes','Inherited spring passes (set to zero)']])localField(root,label,op.settings,key)}if(op.strategy==='drill'){localField(root,'Peck depth Q · mm',op.settings,'step_down','optional');localField(root,'Peck re-entry clearance · mm',op.settings,'peck_clearance','optional')}const note=document.createElement('p');note.className='info-note form-wide';note.textContent='R is an air clearance above stock top (Z=0). XY moves use full setup clearance. Depth locates the drill tip; allow for its point when specifying a full-diameter hole.';root.append(note)}else{for(const [key,label,type] of [['step_down','Step down · mm','optional'],['step_over_percent','Stepover · %','optional'],['radial_allowance','Radial stock to leave · mm','number'],['axial_allowance','Axial stock to leave · mm','number'],['spring_passes','Spring passes','integer'],['finish_feed','Finish feed · mm/min','optional']].filter(([key])=>!(((op.strategy==='area_rough'||(['stock_rough','pocket'].includes(op.strategy)&&isChain))&&['spring_passes','finish_feed'].includes(key))||(op.strategy==='surface_smooth'&&['step_down','spring_passes','radial_allowance'].includes(key))||(curves.has(op.strategy)&&['step_over_percent','radial_allowance'].includes(key))||((['bore','circular','thread','inside_profile','outside_profile'].includes(op.strategy)||(isChain&&!['surface_smooth','area_rough','pocket'].includes(op.strategy)))&&key==='step_over_percent')||(op.strategy==='thread'&&['step_down','spring_passes','finish_feed'].includes(key)))))localField(root,label,op.settings,key,type);if(['pocket','facing','surface_smooth'].includes(op.strategy)&&!isChain){const raster=localField(root,'Raster direction',op.settings,'raster','text',[['bidirectional','Both directions'],['positive_x','Positive X'],['negative_x','Negative X']]);raster.closest('label').hidden=op.strategy==='pocket'&&op.settings.pocket_pattern==='offset'}if(op.strategy==='thread')localField(root,'Thread hand',op.settings,'direction','text',[['clockwise','Right-hand thread'],['counterclockwise','Left-hand thread']]);else if(op.strategy==='engrave')localField(root,'Chain traversal',op.settings,'direction','text',[['counterclockwise','Forward'],['clockwise','Reverse']]);else if(!['facing','slot','surface_smooth','trace'].includes(op.strategy)){localField(root,'Milling direction',op.settings,'milling_mode','text',[['climb','Climb milling'],['conventional','Conventional milling'],['optimized','Optimized · prefer climb, stock-aware links']])}const note=document.createElement('p');note.className='info-note form-wide';note.textContent='Cutter-center compensation uses the selected tool radius plus radial stock allowance: inward for pockets, outward for outside profiles. Compensation sets the geometric side of the boundary. Climb/conventional milling sets travel direction relative to spindle rotation; changing milling direction keeps compensation on the selected side.';root.append(note)}
  if(op.strategy==='area_rough'){root=operationFields('passes');const boundary=localField(root,'Machining boundary',op.settings,'clearing_boundary','text',[['stock','Stock boundary'],['selected','Selected face boundary']]);boundary.value=op.settings.clearing_boundary??(op.model_link?'stock':'selected');boundary.onchange=()=>op.settings.clearing_boundary=boundary.value;localField(root,'Toolpath resolution · mm',op.settings,'surface_step','optional');const note=document.createElement('p');note.className='note form-wide';note.textContent='Offset clearing uses at most 50% of cutter diameter for stepover to cover the remaining core.';root.append(note)}
  if(op.strategy==='area_rough'||(isChain&&['stock_rough','pocket'].includes(op.strategy))){
   root=operationFields('passes');localField(root,'Rest machining from previous roughing',op.settings,'rest_machining','checkbox');
  }
  if(['pocket','circular_pocket'].includes(op.strategy)){root=operationFields('passes');if(op.strategy==='pocket'&&!isChain){const pattern=localField(root,'Clearing pattern',op.settings,'pocket_pattern','text',[['offset','Offset contours'],['raster','Parallel raster']]);pattern.onchange=()=>{op.settings.pocket_pattern=pattern.value;$('editor').querySelector('[data-field-key=raster]').closest('label').hidden=pattern.value!=='raster'}}}
  if(['pocket','circular_pocket','area_rough'].includes(op.strategy)||(isChain&&op.strategy==='stock_rough')){
   root=operationFields('passes');
   const entry=[['plunge','Plunge'],['ramp','Ramp']];
   if(!isChain&&op.strategy!=='area_rough')entry.push(['helix','Helix']);
   localField(root,'Entry',op.settings,'entry','text',entry);
   localField(root,'Maximum ramp angle · °',op.settings,'ramp_angle','optional');
   localField(root,'Ramp feed override · mm/min',op.settings,'ramp_feed','optional');
  }
  root=operationFields('feeds');for(const [key,label] of [['feed','Cut feed override · mm/min'],['plunge',drilling?'Drilling feed override · mm/min':'Plunge override · mm/min'],['spindle_rpm','Spindle override · RPM']])localField(root,label,op.settings,key,'optional');const help=document.createElement('p');help.className='info-note form-wide';help.textContent='Blank overrides inherit the selected cutting preset. These values affect this operation only.';root.append(help);
  root=operationFields('heights');
  if(!drilling){
   const lift=localField(root,'Rapid Z lift',op.settings,'rapid_lift','text',[['','Use milling mode'],['automatic','Automatic from stock and fixtures'],['setup','Full setup clearance']]);
   lift.value=op.settings.rapid_lift||'';lift.onchange=()=>{op.settings.rapid_lift=lift.value||null};
  }
  for(const [key,label] of [['clearance','Clearance override · mm'],...(drilling?[['retract','R plane · mm']]:[['stock_clearance','Remaining-stock clearance · mm']]),...(!isSurface(op.strategy)?[['path_tolerance','Chord tolerance · mm']]:[])])localField(root,label,op.settings,key,'optional');
  if(isSurface(op.strategy)&&op.strategy!=='waterline_finish'){
   const accuracy=section(root,'Surface accuracy');
   localField(accuracy,usesAngle(op.strategy)?'Surface sampling · mm':'Roughing grid · mm',op.settings,'surface_step','optional');
   if(usesAngle(op.strategy))localField(accuracy,'Contact tolerance · mm',op.settings,'path_tolerance','optional');
   const hint=document.createElement('p');hint.className='info-note form-wide';hint.textContent=usesAngle(op.strategy)?'↔ Stepover sets the spacing between finishing passes. Surface sampling sets the minimum adaptive span and contact subdivision size; flat runs are combined. Contact tolerance bounds local contact approximation where possible; smaller values take longer. A faceted STL stays faceted. These settings are separate from simulation detail.':'▦ Roughing uses a bounded grid for bulk removal. Keep it coarser and leave stock for a separate finishing pass; fine finishing does not use the whole-blank grid.';accuracy.append(hint);
  }
  updateInheritance();tab('operation','geometry');
 }
 $('save-operation').onclick=()=>submit($('editor'),async()=>{await api.edit({kind:'save_operation',index:operationDraft.index,expected:operationDraft.expected,operation:operationDraft.op});if(operationDraft.index===null)api.select(api.project().operations.length-1);close('operation-dialog');api.render();api.status('Operation saved. Generate to refresh paths.')});$('discard-operation').onclick=()=>close('operation-dialog');
 let inheritanceRequest=0;
 function updateInheritance(){const request=++inheritanceRequest,op=operationDraft?.op;if(!op)return;api.call('operation-defaults',{data:JSON.stringify(op)}).then(values=>{if(request!==inheritanceRequest||operationDraft?.op!==op)return;const vWidth=$('editor').querySelector('[data-v-width]');if(vWidth&&op.settings.chamfer_auto_depth){
   const depth=$('editor').querySelector('[data-field-key=depth]');
   if(values.chamfer_tip_depth!=null&&depth)managedField(depth,values.chamfer_tip_depth);
   vWidth.textContent=values.chamfer_tip_depth==null?'Select a chamfer mill with a matching angle and sufficient cutting diameter.':`Calculated tip depth ${values.chamfer_tip_depth.toFixed(3)} mm below the upper edge.`;
  }else if(vWidth)vWidth.textContent=values.v_width?`At this penetration: ${Number(op.strategy==='chamfer'?(op.settings.chamfer_width??0.3):values.v_width).toFixed(3)} mm ${op.strategy==='chamfer'?'chamfer width per side':'V-groove width'}.`:'Choose a chamfer mill to resolve the cutting width.';for(const input of $('editor').querySelectorAll('[data-field-key]')){const key=input.dataset.fieldKey;if(input.dataset.managed)continue;if(key==='milling_mode'&&op.settings.milling_mode==null)input.value=values.milling_mode;if(['tool_id','preset_id'].includes(key)&&input.options){input.options[0].textContent=key==='tool_id'?`Setup default (${values.tool_name})`:`Tool default (${values.preset_name||'default preset'})`;input.dataset.inherited=String(input.value==='')}if(input.placeholder&&values[key]!==undefined){const unit=(input.getAttribute('aria-label')||'').split('·')[1]?.trim()||'';inheritedField(input,values[key],unit,['clearance','retract','start_depth'].includes(key)?'setup':'tool / default')}}}).catch(()=>{});}
 function operationKinds(strategy){return strategy==='thread'?['thread_mill']:['engrave','chamfer'].includes(strategy)?['chamfer_mill']:isDrilling(strategy)?['drill']:isSurface(strategy)?['flat_end_mill','ball_end_mill']:strategy==='facing'?['flat_end_mill','face_mill']:['flat_end_mill']}
 function tools(){return api.project()?.tool_library.tools||[]}
 function choosingForOperation(){
  return toolContext==='operation'&&$('operation-dialog').open&&operationDraft;
 }
 function canUseTool(tool){
  return !['holder','probe'].includes(tool.kind)&&tool.uses.includes(api.project().process)
   &&(!choosingForOperation()||operationKinds(operationDraft.op.strategy).includes(tool.kind));
 }
 function toolIssue(tool){
  const issues=api.presentation().tool_issues;
  return issues?.[tool.id]||(tool.holder!=null&&issues?.[tool.holder]?'Check the attached holder.':'');
 }
 function toolTable(){
  const root=$('tool-table');root.replaceChildren();
  const issues=api.presentation().tool_issues||{};
  const count=Object.keys(issues).length;
  const summary=$('library-status');
  summary.hidden=!count;
  summary.textContent=count?`${count} invalid ${count===1?'entry':'entries'} · correct or delete before export.`:'';

  const query=$('library-search').value.toLowerCase(),type=$('library-type');
  if(type.options.length===1)for(const spec of api.catalog().tools)type.add(new Option(spec.label,spec.id));
  const rows=tools().filter(t=>(!type.value||t.kind===type.value)&&`T${t.post.number} ${t.name} ${t.kind} ${t.vendor}`.toLowerCase().includes(query));
  for(const tool of rows){
   const tr=document.createElement('tr'),name=document.createElement('td'),line=document.createElement('div');
   tr.dataset.libraryId=tool.id;line.className='table-name';
   line.innerHTML=icon(tool.kind==='drill'?'drill':tool.kind==='holder'||tool.kind==='probe'?'library':tool.kind==='ball_end_mill'?'parallel_finish':'pocket');
   const label=document.createElement('span');label.textContent=`T${tool.post.number} · ${tool.name}`;
   line.append(label);name.append(line);tr.append(name);
   const issue=toolIssue(tool);
   if(issue){
    const warning=document.createElement('div');warning.className='tool-warning';warning.textContent=issue;name.append(warning);
   }
   const diameter=tool.geometry.diameter??tool.geometry.body_diameter;
   for(const text of [api.catalog().tools.find(t=>t.id===tool.kind)?.label||tool.kind,diameter!=null?`${diameter.toFixed(2)} mm`:'—',tool.kind==='holder'?'—':String(tool.presets.length),tool.uses.map(processLabel).join(', ')]){
    const td=document.createElement('td');td.textContent=text;tr.append(td);
   }
   const td=document.createElement('td'),actions=document.createElement('div');actions.className='actions';
   const button=(title,fn,disabled=false)=>{
    const b=document.createElement('button');b.type='button';b.textContent=title;b.onclick=fn;b.disabled=disabled;
    if(disabled)b.title=issue;
    if(title==='Delete')b.className='danger-action';
    actions.append(b);
   };
   if(canUseTool(tool))button('Use',()=>useTool(tool),!!issue);
   button('Edit',()=>editTool(tool.id));
   button('Duplicate',()=>duplicateTool(tool),!!issue);
   button('Delete',()=>removeTool(tool));
   td.append(actions);tr.append(td);
   tr.ondblclick=event=>{if(!event.target.closest('button'))editTool(tool.id)};
   root.append(tr);
  }
  if(!rows.length)empty(root,'No matching tools. Create a definition or import a library.',6);
 }
 function libraryNotice(text,dialog=$('tool-library-dialog')){
  dialog.querySelector('.library-notice')?.remove();
  const notice=document.createElement('div');notice.className='library-notice';
  notice.setAttribute('role','status');notice.textContent=text;dialog.append(notice);
  setTimeout(()=>notice.remove(),4000);
 }
 function clearLibraryMessage(){
  $('tool-library-dialog').querySelector('.dialog-message').hidden=true;
 }
 async function importLibrary(data,prefix){
  const replace=$('replace-library').checked;
  if(replace&&tools().length&&!api.project().operations.length&&!await confirmAction({title:'Replace the project tool library?',message:'Existing entries will be removed. Check the imported controller bindings before use.',accept:'Replace',destructive:true}))return;
  await api.edit({kind:'import_library',data,replace});
  $('library-search').value='';$('library-type').value='';$('replace-library').checked=false;
  clearLibraryMessage();toolTable();
  libraryNotice(replace?'Library replaced. Check the controller bindings.':'Copies added with fresh local tool numbers.');
  api.status(prefix+(replace?' · library replaced. Check controller bindings.':' · added copies with local controller bindings cleared.'));
 }
 async function openTools(context='setup'){
  toolContext=context;
  $('tool-setup').hidden=context==='operation';
  await api.task(async()=>{
   if(!tools().length&&(api.project().operations.length||context==='operation')){
    await api.edit({kind:'initialize_tools'});
    if(context==='operation'&&Number.isInteger(operationDraft?.index))operationDraft.expected=copy(api.project().operations[operationDraft.index]);
   }
   toolTable();open('tool-library-dialog');
  });
 }
 function editTool(id){clearLibraryMessage();api.focusTool(id);api.renderLibrary();open('tool-editor-dialog')}
 function duplicateTool(tool){
  return api.task(async()=>{
   await api.edit({kind:'duplicate_tool',id:tool.id});
   const copy=tools().at(-1);
   if($('tool-editor-dialog').open)editTool(copy.id);
   else{$('library-search').value='';toolTable();$('tool-table').querySelector(`[data-library-id="${copy.id}"]`)?.scrollIntoView({block:'nearest'})}
   api.status(`Duplicated as T${copy.post.number} · ${copy.name}`);
  });
 }
 function removeTool(selected){
  return api.task(async()=>{
   const p=api.project(),tool=tools().find(t=>t.id===selected.id);
   if(!tool)throw Error('This tool no longer exists.');
   const name=t=>`T${t.post.number} · ${t.name}`;
   const operations=p.operations.filter(op=>(op.tool_id??p.active_tool)===tool.id);
   const attached=tools().filter(t=>t.id!==tool.id&&t.holder===tool.id);
   const active=p.active_tool===tool.id;
   const assigned=operations.length||attached.length;
   const holder=tool.kind==='holder';
   const details=active?['Setup default']:[];
   for(const op of operations){
    const preset=tool.presets.find(item=>item.id===(op.preset_id??tool.default_preset));
    details.push(`${op.name}${op.enabled?'':' (disabled)'} · ${preset?.name||'Missing preset'}`);
   }
   for(const t of attached)details.push(name(t));
   if(choosingForOperation()&&(assigned||(operationDraft.op.tool_id??p.active_tool)===tool.id))
    throw Error('Finish or cancel the operation draft before replacing an assigned tool.');
   if(assigned){
    const options=tools().filter(t=>t.kind===tool.kind&&t.id!==tool.id&&!toolIssue(t)
      &&(holder||t.uses.includes(p.process))).map(t=>{
     const preset=t.presets.find(item=>item.id===t.default_preset);
     const diameter=holder?t.geometry.bore_diameter:t.geometry.diameter;
     return [t.id,`${name(t)}${diameter!=null?' · Ø'+diameter+' mm':''}${holder?'':' · '+preset.name}`];
    });
    if(!options.length){
     const reason=attached.length?`Holder used by ${name(attached[0])}.`:`Tool assigned to operation “${operations[0].name}”.`;
     throw Error(reason+' Create or repair another entry of the same type, then choose Delete again.');
    }
    const replacement=await confirmAction({
     title:`Replace and delete ${name(tool)}?`,
     message:holder?'Update these tools and remove the old holder. Clamping ranges will be checked before saving.':
      'Update the assignments below and remove the old tool. All affected operations will use the replacement’s default preset. Operation overrides stay in place.',
     details,choice:{label:holder?'Replacement holder':'Replacement tool',options},
     accept:'Replace and delete',destructive:true
    });
    if(!replacement)return;
    await api.edit({kind:'replace_and_remove_tool',id:tool.id,replacement:Number(replacement)});
   }else{
    if(!await confirmAction({title:`Delete ${name(tool)}?`,message:active?'Remove the setup default from the project library?':'Remove this entry from the project library?',accept:'Delete',destructive:true}))return;
    await api.edit({kind:'remove_tool',id:tool.id});
   }
   close('tool-editor-dialog');
   clearLibraryMessage();
   const message=assigned?'Assignments updated. Review the setup and regenerate paths.':`Deleted ${name(tool)}`;
   if($('tool-library-dialog').open)libraryNotice(message);
   api.status(message);
  });
 }
 function useTool(selected){
  return api.task(async()=>{
   const tool=tools().find(t=>t.id===selected.id);
   if(!tool||!canUseTool(tool))throw Error('Choose a compatible tool for this operation.');
   if(toolIssue(tool))throw Error(toolIssue(tool));
   if(choosingForOperation()){
    operationDraft.op.tool_id=tool.id;operationDraft.op.preset_id=tool.default_preset;
    drawOperation();tab('operation','tool');
   }else{
    const p=api.project();p.active_tool=tool.id;p.active_preset=tool.default_preset;
    await api.changed();api.render();api.status('Setup default tool selected');
   }
   close('tool-editor-dialog');close('tool-library-dialog');
  });
 }
 function empty(root,text,columns){const tr=document.createElement('tr'),td=document.createElement('td');td.colSpan=columns;td.className='empty-row';td.textContent=text;tr.append(td);root.append(tr)}
 $('library-search').oninput=toolTable;$('library-type').onchange=toolTable;
 $('library-new-tool').onclick=()=>{const choose=$('create-tool-type');choose.replaceChildren();for(const spec of api.catalog().tools)choose.add(new Option(`${spec.group} · ${spec.label}`,spec.id));choose.value=$('library-type').value||'flat_end_mill';open('new-tool-dialog')};
 $('create-library-tool').onclick=()=>api.task(async()=>{await api.edit({kind:'add_library_tool',tool_kind:$('create-tool-type').value});const tool=tools().at(-1);$('library-type').value='';$('library-search').value='';toolTable();close('new-tool-dialog');editTool(tool.id);api.status('New tool added. Existing tools and operation assignments are retained.')});$('library-export').onclick=()=>api.task(async()=>api.download(await api.call('tool-library'),'tools.cam-tools.json'));
 $('library-save-device').onclick=()=>api.task(async()=>{const data=await api.call('tool-library');localStorage.setItem('oc-tool-library-v1',data);clearLibraryMessage();libraryNotice('Tool library saved on this device');api.status('Tool library saved on this device')});$('library-open-device').onclick=()=>api.task(async()=>{const data=localStorage.getItem('oc-tool-library-v1');if(!data)throw Error('No saved device library. Save or import a library first.');await importLibrary(data,'Saved tools loaded')});
 function allMachines(){return [...(api.catalog().machines||[]).map((record,index)=>({id:`builtin-${index}`,source:'Template',record})),...customMachines.map(item=>({...item,source:'Device'}))]}
 function persistMachines(){localStorage.setItem('oc-machines-v1',JSON.stringify(customMachines))}
 async function restoreLibraries(){if(!customMachines.length)return;try{const records=await api.call('machine-records',{data:JSON.stringify({format_version:1,machines:customMachines.map(m=>m.record)})});customMachines=records.map((record,i)=>({id:customMachines[i].id||createId(),record}))}catch{customMachines=[];api.status('The saved device machine library could not be read. Import a valid library to restore it.',true)}}
 function machineTable(){const root=$('machine-table');root.replaceChildren();const query=$('machine-search').value.toLowerCase();for(const item of allMachines().filter(item=>`${item.record.name} ${postLabel(item.record.post.processor)}`.toLowerCase().includes(query))){const r=item.record,tr=document.createElement('tr');const cell=document.createElement('td');const name=document.createElement('div');name.className='table-name';name.innerHTML=icon('machine');const text=document.createElement('span');text.textContent=r.name;name.append(text);cell.append(name);tr.append(cell);const m=r.profile.machine;for(const value of [processLabel(r.profile.process),postLabel(r.post.processor),m.axis_max.map((v,i)=>(v-m.axis_min[i]).toFixed(0)).join(' × '),item.source]){const td=document.createElement('td');td.textContent=value;tr.append(td)}const td=document.createElement('td'),actions=document.createElement('div');actions.className='actions';for(const [label,fn] of [['Use',()=>api.task(async()=>{await api.edit({kind:'use_machine',record:r});close('machine-library-dialog');api.status(`${r.name} applied with ${postLabel(r.post.processor)} output`)})],['Edit',()=>editMachine(item)],['Duplicate',()=>editMachine({...item,id:null,record:{...copy(r),name:r.name+' copy'}})]]){const button=document.createElement('button');button.textContent=label;button.onclick=fn;actions.append(button)}if(item.source==='Device'){const b=document.createElement('button');b.textContent='Delete';b.onclick=()=>api.task(async()=>{customMachines=customMachines.filter(m=>m.id!==item.id);persistMachines();machineTable()});actions.append(b)}td.append(actions);tr.append(td);root.append(tr)}if(!root.children.length)empty(root,'No matching machine definitions.',6)}
 function openMachines(){machineTable();open('machine-library-dialog')}
 function editMachine(item){machineDraft=copy(item.record);machineEditId=item.source==='Device'?item.id:null;const root=$('machine-record-fields');root.replaceChildren();const panels={};for(const key of ['general','travel','cutting','controller']){const panel=document.createElement('section');panel.dataset.tabPanel=`machine-record:${key}`;panel.className='form-grid';panels[key]=panel;root.append(panel)}const m=machineDraft.profile.machine;localField(panels.general,'Definition name',machineDraft,'name','text');for(const key of ['manufacturer','model','controller','serial'])localField(panels.general,key[0].toUpperCase()+key.slice(1),m.configuration,key,'text');triple(panels.travel,'Axis minimum',m.axis_min,'mm');triple(panels.travel,'Axis maximum',m.axis_max,'mm');triple(panels.travel,'Work origin',m.work_origin,'mm');localField(panels.travel,'Enforce travel limits',m,'enforce_limits','checkbox');localField(panels.travel,'Check tool reach',m,'check_tool_reach','checkbox');for(const [key,label] of [['rapid_feed','Rapid feed · mm/min'],['max_feed','Maximum feed · mm/min'],['max_spindle_rpm','Maximum spindle · RPM']])localField(panels.cutting,label,m,key);triple(panels.cutting,'Axis feed limit',m.configuration.axis_feed,'mm/min');triple(panels.cutting,'Axis acceleration',m.configuration.axis_acceleration,'mm/s²');localField(panels.cutting,'Minimum spindle · RPM',m.configuration,'minimum_rpm','integer');localField(panels.cutting,'Allow reverse spindle',m.configuration,'reverse_spindle','checkbox');const processor=localField(panels.controller,'Postprocessor',machineDraft.post,'processor','text',api.catalog().posts.filter(p=>p.id!=='klipper'||machineDraft.profile.process==='printing_3d').map(p=>[p.id,p.label]));motionOutputField(localField,panels.controller,machineDraft.post,processor,api.catalog().posts);localField(panels.controller,'Work offset',machineDraft.post,'work_offset','text',['G54','G55','G56','G57','G58','G59'].map(v=>[v,v]));localField(panels.controller,'Coolant',machineDraft.post,'coolant','text',[['off','Off'],['flood','Flood']]);localField(panels.controller,'Use tool coolant',machineDraft.post,'use_tool_coolant','checkbox');localField(panels.controller,'Tool change mode',m.tool_changer,'mode','text',[['mounted_tool','Mounted tool'],['manual','Manual multi-tool changes'],['milling_atc','Milling ATC'],['turning_turret','Turning turret']]);localField(panels.controller,'Tool changer capacity',m.tool_changer,'capacity','integer');localField(panels.controller,'Controller-managed changer',m.tool_changer,'controller_managed','checkbox');const change=document.createElement('button');change.textContent='Set manual tool-change position';change.onclick=()=>{m.tool_changer.manual_position??=[0,0,20];change.remove();triple(panels.controller,'Manual change work position',m.tool_changer.manual_position,'mm')};panels.controller.append(change);if(m.tool_changer.manual_position){change.remove();triple(panels.controller,'Manual change work position',m.tool_changer.manual_position,'mm')}tab('machine-record','general');open('machine-editor-dialog')}
 $('machine-search').oninput=machineTable;$('new-machine').onclick=()=>api.task(async()=>{const r=await api.call('machine-record');r.name='New machine';editMachine({record:r,id:null})});$('save-active-machine').onclick=()=>api.task(async()=>{const record=await api.call('machine-record');customMachines.push({id:createId(),record});persistMachines();machineTable();api.status('Active machine saved in the device library')});
 $('save-machine-record').onclick=()=>submit($('machine-record-fields'),async()=>{machineDraft.profile.machine.name=machineDraft.name;const [record]=await api.call('machine-records',{data:JSON.stringify(machineDraft)});const item={id:machineEditId||createId(),record};if(machineEditId)customMachines=customMachines.map(m=>m.id===machineEditId?item:m);else customMachines.push(item);persistMachines();machineTable();close('machine-editor-dialog');api.status('Machine definition saved on this device')});$('export-machines').onclick=()=>api.download(JSON.stringify({format_version:1,machines:allMachines().map(m=>m.record)},null,2),'machines.cam-machines.json');
 async function importMachine(file){if(file.size>8*1024*1024)throw Error('Machine library exceeds 8 MiB');const records=await api.call('machine-records',{data:await file.text()});for(const record of records)customMachines.push({id:createId(),record});persistMachines();machineTable();api.status(`${records.length} machine definition(s) imported into the device library`)}
 function openVise(model){
 viseId=model?.id??null;viseDraft=copy(model?.vise||{jaw_width:100,jaw_depth:12,grip:3,clearance:1,reserve_backing:true});const root=$('vise-fields');root.replaceChildren();
 const picture=document.createElement('div');picture.className='vise-guide';picture.innerHTML=`<svg viewBox="0 0 440 210" role="img" aria-label="Side view of stock seated in vise jaws. Grip is the stock below the jaw tops. Backing is material under the finished part."><defs><marker id="seat-arrow" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M10 0L0 5L10 10" fill="none" stroke="currentColor"/></marker></defs><path d="M65 135H290V190H65Z" fill="#647b8c"/><path d="M105 40H255V150H105Z" fill="#e6b866" stroke="#986818"/><path d="M117 50H243V110H117Z" fill="#80b9cc" stroke="#246b84"/><path d="M55 115H105V170H55ZM255 115H305V170H255Z" fill="#869aa9" stroke="#435d70"/><path d="M90 115H275" stroke="#1565b5" stroke-dasharray="5 3"/><g stroke="#1565b5" marker-start="url(#seat-arrow)" marker-end="url(#seat-arrow)"><path d="M325 115V150"/><path d="M185 112V148"/></g><g fill="currentColor" font-size="13"><text x="308" y="105">Grip depth ↕</text><text x="130" y="32">Finished part</text><text x="130" y="207">Gold = raw stock / backing</text><text x="310" y="166">Jaw tops</text></g></svg>`;root.append(picture);
 const fields=section(root,'Seat stock in jaws');
 const descriptions={jaw_width:['Jaw width · mm','↔ Length of the jaws across the stock.'],jaw_depth:['Jaw thickness · mm','↔ Thickness of each jaw behind its gripping face.'],grip:['Seating / grip depth · mm','↕ Stock held below the jaw tops. Increase this to seat the blank deeper.'],clearance:['Finished part above jaws · mm','↕ Minimum material clearance between the finished part bottom and jaw tops when backing is reserved.']};
 for(const [key,[label,description]] of Object.entries(descriptions)){const input=localField(fields,label,viseDraft,key);input.title=description;const note=document.createElement('p');note.className='setting-help form-wide';note.textContent=description;fields.append(note)}
 localField(fields,'Add backing stock if needed for grip + clearance',viseDraft,'reserve_backing','checkbox');
 const note=document.createElement('p');note.className='info-note form-wide';note.textContent='Backing allowance is extra material below the finished part. Seating depth is how much of the blank the jaws grip. Reserving backing can increase blank thickness; it does not move the finished model. Imported fixtures use their measured position and rotation in Workholding.';fields.append(note);
 open('vise-dialog')}
 $('add-example-vise').onclick=()=>openVise();$('place-vise').onclick=()=>submit($('vise-fields'),async()=>{await api.edit({kind:'place_example_vise',id:viseId,spec:viseDraft});close('vise-dialog');buildStockForm();api.viewport.fit('all');api.status('Stock seated in the example vise. Review measured workholding and collision checks before machining.')});$('import-fixture').onclick=()=>{$('import-role').value='vise';open('import-dialog')};
 function lookAtSetting(target){
  closeAll();
  let root,match;
  if(target.kind==='operation'){
   if(!api.project().operations[target.index])return;
   openOperation(target.index);root=$('operation-dialog');tab('operation',target.tab);
   match=input=>input.dataset.fieldKey===target.field;
  }else if(target.kind==='machine'){
   open('active-machine-dialog');root=$('active-machine-dialog');
   match=input=>input.getAttribute('aria-label')?.toLowerCase()===target.label.toLowerCase();
  }else if(target.kind==='fixture'||target.kind==='setup'){
   openSetup(target.kind==='fixture'?'workholding':target.tab);root=$('setup-dialog');
   const scope=target.kind==='fixture'?root.querySelector(`details[data-model-id="${target.id}"]`):null;
   match=input=>target.kind==='fixture'?scope?.contains(input)&&input.dataset.fieldKey==='frame':input.dataset.fieldKey===target.field;
  }else{
   setBrowser(true);$('add').focus();return;
  }
  for(const marked of document.querySelectorAll('.issue-setting'))marked.classList.remove('issue-setting');
  let control=[...root.querySelectorAll('[data-field-key],input[aria-label],select[aria-label]')].find(input=>match(input)&&!input.closest('[hidden]'));
  if(!control&&target.kind==='operation'){
   tab('operation','geometry');control=root.querySelector('[data-field-key=pick_geometry], [data-field-key=depth]');
  }
  if(!control)control=root.querySelector('.dialog-body');
  for(let ancestor=control;ancestor&&ancestor!==root;ancestor=ancestor.parentElement){
   if(ancestor.tagName==='DETAILS')ancestor.open=true;
  }
  control.classList.add('issue-setting');
  control.scrollIntoView({block:'center'});
  if(!control.matches('input,select,textarea,button'))control.tabIndex=-1;
  control.focus({preventScroll:true});
 }
 function openInspect(){open('inspect-dialog')}
 function openSimulation(){open('stock-simulation-dialog')}
 $('library-examples').onclick=()=>api.task(async()=>{await api.edit({kind:'add_example_tools'});api.renderLibrary();api.status('Example tools added to the library')});
 $('software-settings').onclick=()=>{const draft=copy(prefs);const root=$('software-fields');root.replaceChildren();const fields=section(root,'Workspace preferences');localField(fields,'Simulation calculation budget',draft,'simulationBudget','text',[['auto','Auto · use available device capacity'],['50000000','Standard · 50 million'],['100000000','Extended · 100 million'],['200000000','High · 200 million']]);localField(fields,'Theme',draft,'theme','text',[['light','Light'],['dark','Dark'],['system','System']]);localField(fields,'Control density',draft,'density','text',[['compact','Compact'],['comfortable','Comfortable']]);localField(fields,'Default projection',draft,'defaultView','text',[['axo','Axonometric'],['iso','Isometric'],['top','Top'],['front','Front']]);localField(fields,'Default STL / OBJ units',draft,'importUnits','text',[['mm','Millimetres'],['inch','Inches']]);for(const [key,label] of [['autoGenerate','Automatically generate toolpaths after changes'],['grid','Show grid'],['axes','Show coordinate axes'],['rapids','Show rapid moves'],['autoFrame','Frame models after import'],['inspector','Show selection panel on wide screens']])localField(fields,label,draft,key,'checkbox');$('save-software').onclick=()=>{prefs=draft;applyPreferences();api.viewport.setView(prefs.defaultView);close('software-dialog');try{localStorage.setItem('oc-preferences-v1',JSON.stringify(prefs));api.status('Software preferences saved on this device')}catch{api.status('Preferences applied for this session. Browser storage is unavailable or full.',true)}};open('software-dialog')};
 function projectProperties(){$('project-name').value=api.project().name;open('project-dialog')}$('rename-project').onclick=projectProperties;$('save-project-name').onclick=()=>api.task(async()=>{api.project().name=$('project-name').value.trim()||'Untitled project';await api.changed();api.render();close('project-dialog')});
 $('tree-stock').onclick=()=>openSetup('stock');$('tree-model').ondblclick=()=>api.project().part?openSetup('stock'):open('import-dialog');$('tree-machine').onclick=()=>open('active-machine-dialog');$('choose-machine').onclick=openMachines;$('choose-tools').onclick=()=>openTools();$('edit-machine').onclick=()=>open('active-machine-dialog');$('edit-selected').onclick=()=>openOperation();$('browser-toggle').onclick=()=>setBrowser(document.body.dataset.browser!=='true');$('browser-close').onclick=()=>setBrowser(false);$('fit-all').onclick=()=>api.viewport.fit('all');document.querySelectorAll('[data-view]').forEach(b=>b.onclick=()=>api.viewport.setView(b.dataset.view==='home'?prefs.defaultView:b.dataset.view));$('brand-home').onclick=event=>{event.preventDefault();closeAll();api.home()};
 $('add').onclick=()=>{setBrowser(false);category='2d';setRibbonCollapsed(false);$('ribbon-commands').scrollLeft=0;ribbon();api.status('Choose an operation from the 2.5D, 3D or drilling ribbon.')};
 function navigate(pane){closeAll();if(pane==='import')open('import-dialog');else if(pane==='setup')openSetup('stock');else{closeAll();setBrowser(true)}}
 document.querySelector('[data-go-pane=operations]').onclick=()=>submitStock(async()=>{await applyStock(false);navigate('operations')});
 function afterImport(role){close('import-dialog');if(prefs.autoFrame)api.viewport.fit(role==='part'?undefined:{model:api.project().workspace.at(-1).id});if(role==='part')setBrowser(false)}
 function homeIcons(){document.querySelectorAll('.process-card').forEach(card=>{const span=document.createElement('span');span.className='process-image';span.innerHTML=icon(card.dataset.process,'illustration');card.prepend(span)})}
 applyPreferences();paintIcons();
 return {libraryNotice,importLibrary,useTool,canUseTool,toolIssue,removeTool,duplicateTool,submit,showFeatures,hideBrowser:()=>setBrowser(false),restoreLibraries,render,navigate,openOperation,newOperation,resumeOperation,openPlanning,openTools,openMachines,importMachine,afterImport,openVise,close,closeAll,homeIcons,applyPreferences,prefs:()=>prefs,openInspect,open,lookAtSetting};
}

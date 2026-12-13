import {operationRgb} from './help.js';
import {ThreeView} from './three-view.js';
// Presentation only: display coordinates never feed machining calculations.
export class Viewport {
 constructor(canvas,requestDraw,onStatus){
  this.canvas=canvas;canvas.camViewport=this;this.requestDraw=requestDraw;this.onStatus=onStatus;this.buffers=[];this.zoom=1;this.pan=[0,0];this.yaw=-Math.PI/4;this.elevation=Math.asin(1/Math.sqrt(3));this.pointers=new Map();this.scene=null;this.highlight=null;this.preset='axo';this.controls={dark:false,grid:true,axes:true,rapids:true};this.includeReferences=false;
  this.gl=canvas.getContext('webgl',{alpha:false,antialias:true,powerPreference:'low-power'});
  if(this.gl){try{this.initGL()}catch(error){onStatus(`3D renderer failed: ${error.message}`,true);this.gl=null}}
  if(!this.gl)this.ctx=canvas.getContext('2d');
  canvas.addEventListener('webglcontextlost',event=>{event.preventDefault();this.lost=true;onStatus('3D graphics paused by the browser. Waiting to restore the view…',true)});
  canvas.addEventListener('webglcontextrestored',()=>{this.lost=false;this.toolSource=null;this.scene=null;requestDraw();onStatus('3D view restored')});
  canvas.addEventListener('pointerdown',event=>{this.pickStart=this.pointers.size===0&&event.button===0?[event.clientX,event.clientY]:null;canvas.setPointerCapture(event.pointerId);this.pointers.set(event.pointerId,[event.clientX,event.clientY]);this.gesture=null;if(this.pointers.size===1&&(event.button===1||event.pointerType==='touch'))this.beginOrbit(event.clientX,event.clientY);if(this.pointers.size===2){const points=[...this.pointers.values()];this.gesture={distance:Math.hypot(points[0][0]-points[1][0],points[0][1]-points[1][1]),center:[(points[0][0]+points[1][0])/2,(points[0][1]+points[1][1])/2]}}});
  canvas.addEventListener('pointermove',event=>{
   if(!this.pointers.has(event.pointerId)){if(this.onHover&&this.pickRay){const rect=canvas.getBoundingClientRect();this.onHover(this.pickRay(event.clientX-rect.left,event.clientY-rect.top));}return;}
   const old=this.pointers.get(event.pointerId);this.pointers.set(event.pointerId,[event.clientX,event.clientY]);const points=[...this.pointers.values()];
   if(points.length===2){const distance=Math.hypot(points[0][0]-points[1][0],points[0][1]-points[1][1]),center=[(points[0][0]+points[1][0])/2,(points[0][1]+points[1][1])/2];if(this.gesture){const rect=canvas.getBoundingClientRect();this.magnify(distance/Math.max(1,this.gesture.distance),[this.gesture.center[0]-rect.left,this.gesture.center[1]-rect.top]);this.pan[0]+=center[0]-this.gesture.center[0];this.pan[1]+=center[1]-this.gesture.center[1]}this.gesture={distance,center}}
   else if(event.shiftKey||event.buttons===2){this.pan[0]+=event.clientX-old[0];this.pan[1]+=event.clientY-old[1]}
   else if(event.buttons===4||event.pointerType==='touch'){this.yaw-=(event.clientX-old[0])*.012;this.elevation=Math.max(-Math.PI/2,Math.min(Math.PI/2,this.elevation+(event.clientY-old[1])*.012));this.preset='orbit'}
   requestDraw();
  });
  canvas.addEventListener('pointerleave',()=>this.onHover?.(null));
  const release=event=>{const start=this.pickStart;this.pickStart=null;this.pointers.delete(event.pointerId);this.gesture=null;if(event.type==='pointerup'&&start&&Math.hypot(event.clientX-start[0],event.clientY-start[1])<5&&this.pickRay){const rect=canvas.getBoundingClientRect();const ray=this.pickRay(event.clientX-rect.left,event.clientY-rect.top);if(this.onPick)this.onPick(ray);else this.onInspect?.(ray,{x:event.clientX-rect.left,y:event.clientY-rect.top})}};
  canvas.addEventListener('pointerup',release);canvas.addEventListener('pointercancel',release);canvas.addEventListener('lostpointercapture',release);canvas.addEventListener('contextmenu',event=>event.preventDefault());
  canvas.addEventListener('wheel',event=>{event.preventDefault();const rect=canvas.getBoundingClientRect();this.magnify(Math.exp(-event.deltaY*.001),[event.clientX-rect.left,event.clientY-rect.top])},{passive:false});

 }
 initGL(){this.three=new ThreeView(this.canvas,this.gl);this.canvas.camViewport=this;}
 release(item){if(item?.three)this.three?.remove(item.three)}
 setView(preset){this.preset=preset;this.yaw=['top','bottom','front'].includes(preset)?-Math.PI/2:preset==='right'?0:-Math.PI/4;this.elevation=preset==='top'?Math.PI/2:preset==='bottom'?-Math.PI/2:['front','right'].includes(preset)?0:preset==='axo'?Math.PI/6:Math.asin(1/Math.sqrt(3));this.fit(this.fitTarget||(this.includeReferences?'all':'part'))}
 fit(mode='part'){this.cameraFrame=null;this.focusBounds=null;this.fixedScale=null;this.screenAnchor=null;this.fitTarget=typeof mode==='object'?mode:null;this.includeReferences=mode==='all';this.zoom=1;this.pan=[0,0];this.requestDraw()}
 focusPoint(point,span){
  const scale=Math.max(1,Math.min(this.canvas.clientWidth,this.canvas.clientHeight))/span;
  this.cameraFrame={center:[...point],scale};this.focusBounds=null;this.fitTarget=null;
  this.fixedScale=null;this.zoom=1;this.pan=[0,0];this.screenAnchor=null;this.requestDraw();
 }
 // Keep a physical reference steady across a work-origin edit; explicit Fit releases the scale.
 keepPointOnScreen(point,screenPoint){
  if(point?.length<3||screenPoint?.length<2||!point?.slice(0,3).every(Number.isFinite)||!screenPoint?.slice(0,2).every(Number.isFinite))return;
  if(this.viewScale)this.fixedScale=this.viewScale/this.zoom;
  this.screenAnchor={point:[...point],screenPoint:[...screenPoint]};this.requestDraw();
 }
 // Use the visible surface under the pointer as the orbit pivot. Empty space
 // falls back to the plane through the current view centre.
 beginOrbit(clientX,clientY){
  if(!this.cameraFrame||!this.pickRay)return;
  const rect=this.canvas.getBoundingClientRect(),x=clientX-rect.left,y=clientY-rect.top,ray=this.pickRay(x,y);
  const solids=this.buffers.filter(b=>!b.lines&&!b.selection&&!b.setupStock);
  let point=this.three?.pickPoint(ray,solids);
  if(!this.gl){
   let nearest=Infinity;const sub=(a,b)=>a.map((v,i)=>v-b[i]),dot=(a,b)=>a.reduce((n,v,i)=>n+v*b[i],0),cross=(a,b)=>[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]];
   for(const item of solids)for(let i=0;i<item.count;i+=3){const [a,b,c]=[0,1,2].map(j=>Array.from(item.data.subarray((i+j)*6,(i+j)*6+3))),e1=sub(b,a),e2=sub(c,a),h=cross(ray.direction,e2),det=dot(e1,h);if(Math.abs(det)<1e-12)continue;const v=sub(ray.origin,a),u=dot(v,h)/det;if(u<0||u>1)continue;const q=cross(v,e1),w=dot(ray.direction,q)/det;if(w<0||u+w>1)continue;const t=dot(e2,q)/det;if(t>=0&&t<nearest){nearest=t;point=ray.origin.map((v,k)=>v+t*ray.direction[k])}}
  }
  if(!point){const c=this.cameraFrame.center,t=c.reduce((n,v,i)=>n+(v-ray.origin[i])*(-ray.direction[i]),0);point=ray.origin.map((v,i)=>v-t*ray.direction[i])}
  const screen=this.projectWorld(point);// Keep the current picking/projection closures on the same centre array,
  // including a touch tap released before the next animation frame.
  this.cameraFrame.center.splice(0,3,...point);this.pan=[screen[0]-this.canvas.clientWidth/2,screen[1]-this.canvas.clientHeight/2];
 }
 magnify(factor,anchor=[this.canvas.clientWidth/2,this.canvas.clientHeight/2]){if(!Number.isFinite(factor)||factor<=0)return;const next=Math.max(.1,Math.min(30,this.zoom*factor)),ratio=next/this.zoom;this.pan=this.pan.map((pan,i)=>{const offset=anchor[i]-(i?this.canvas.clientHeight:this.canvas.clientWidth)/2;return offset-(offset-pan)*ratio});this.zoom=next;this.requestDraw()}
 upload(data,color,lines=false,retain=true){const item={data,color,lines,count:data.length/6};if(this.gl){item.three=this.three.upload(data,color,lines);delete item.data;}if(retain)this.buffers.push(item);return item}
 mesh(mesh,transform,color,retain=true,key=null,matrix=null){
  if(this.gl){const source=transform&&!matrix?{vertices:mesh.vertices.map(transform),triangles:mesh.triangles}:mesh;const item={color,lines:false,count:mesh.triangles.length*3,matrix};item.three=this.three.mesh(source,color,key);if(retain)this.buffers.push(item);return item}
  const vertices=matrix?mesh.vertices.map(v=>[0,1,2].map(i=>matrix[i]*v[0]+matrix[4+i]*v[1]+matrix[8+i]*v[2]+matrix[12+i])):transform?mesh.vertices.map(transform):mesh.vertices;
  const data=new Float32Array(mesh.triangles.length*18);let offset=0;
  for(const triangle of mesh.triangles){const p=triangle.map(i=>vertices[i]);const u=p[1].map((v,i)=>v-p[0][i]),v=p[2].map((v,i)=>v-p[0][i]);let n=[u[1]*v[2]-u[2]*v[1],u[2]*v[0]-u[0]*v[2],u[0]*v[1]-u[1]*v[0]];const length=Math.hypot(...n)||1;n=n.map(x=>x/length);for(const vertex of p){data.set(vertex,offset);data.set(n,offset+3);offset+=6}}
  return this.upload(data,color,false,retain);
 }
 stockColor(role){return role===0?[.45,.58,.66]:role===1?[.9,.59,.18]:role===2?[.2,.75,.51]:[.45,.7,.4]}
 stockMesh(mesh,roles){
  if(!roles)return this.mesh(mesh,v=>v,this.stockColor());
  for(const role of [0,1,2]){const triangles=mesh.triangles.filter((_,i)=>roles[i]===role);if(triangles.length)this.mesh({vertices:mesh.vertices,triangles},v=>v,this.stockColor(role)).stockRole=role}
 }
 setTool(tool){
  if(this.toolSource===tool)return;
  for(const item of this.toolBuffers||[])this.release(item);
  this.toolSource=tool;
  this.toolBuffers=[];
  if(tool){
   const add=(mesh,section,color)=>{if(mesh?.triangles.length){const item=this.mesh(mesh,v=>v,color,false);item.section=section;this.toolBuffers.push(item)}};
   const [body,cutter]=tool.meshes;
   if(body&&tool.holder_start!=null){
    const holder=[],shaft=[];
    for(const triangle of body.triangles)(triangle.every(i=>body.vertices[i][2]>=tool.holder_start-1e-8)?holder:shaft).push(triangle);
    add({...body,triangles:holder},'holder',[.66,.75,.82]);
    add({...body,triangles:shaft},'shaft',[.66,.75,.82]);
   }else add(body,'shaft',[.66,.75,.82]);
   add(cutter,'cutter',[.95,.65,.18]);
  }
 }
 lines(points,color){const data=new Float32Array(points.length*6);points.forEach((p,i)=>data.set(p,i*6));return this.upload(data,color,true)}
 rebuild(project,workspace,simulation){
  this.canvas.dataset.sceneBuilds=String(Number(this.canvas.dataset.sceneBuilds||0)+1);
  this.release(this.cursorItem);
  for(const item of this.buffers)this.release(item);this.buffers=[];this.scene=project;this.simulation=simulation;this.pathSource=null;this.pathFilter=undefined;this.pathBounds=null;this.pathBuffers=[];this.highlightSource=null;this.highlightBuffer=null;this.cursorItem=null;this.stockPieces=new Map();this.stockBuffers=[];
  const stock=project.stock;this.bounds={min:[0,0,-stock.thickness],max:[stock.width,stock.height,0]};
  const include=p=>{for(let i=0;i<3;i++){this.bounds.min[i]=Math.min(this.bounds.min[i],p[i]);this.bounds.max[i]=Math.max(this.bounds.max[i],p[i])}};
  if(project.part?.visible){const part=project.part,f=part.units==='inches'?25.4:1;const matrix=project._display?.part_transform;const transform=v=>matrix?[0,1,2].map(i=>matrix[0][i]*v[0]+matrix[1][i]*v[1]+matrix[2][i]*v[2]+matrix[3][i]):v.map((x,i)=>x*f+part.offset[i]);for(const v of part.geometry.mesh.vertices)include(transform(v));if(!simulation)this.mesh(part.geometry.mesh,transform,[.6,.79,.88],true,project._display?.part_geometry_key,matrix?.flat())}
  if(!simulation&&this.controls.clampingStock&&project._display?.clamping_stock)this.mesh(project._display.clamping_stock,v=>v,[.9,.69,.3]).setupStock=true;
  this.focusBounds=null;this.allBounds={min:[...this.bounds.min],max:[...this.bounds.max]};for(const model of workspace){for(const p of model.vertices)for(let i=0;i<3;i++){this.allBounds.min[i]=Math.min(this.allBounds.min[i],p[i]);this.allBounds.max[i]=Math.max(this.allBounds.max[i],p[i])}if(model.jaw_motion)for(const index of model.moving_faces||[])for(const vertex of model.triangles[index])for(let i=0;i<3;i++){const value=model.vertices[vertex][i]+model.jaw_motion.from[i];this.allBounds.min[i]=Math.min(this.allBounds.min[i],value);this.allBounds.max[i]=Math.max(this.allBounds.max[i],value)}const moving=new Set(model.moving_faces||[]),color=model.kind==='machine'?[.5,.55,.61]:[.7,.65,.52],bodies=project.workspace?.find(m=>m.id===model.id)?.part.geometry.bodies||[];
   const chunks=bodies.length?bodies.map((body,index)=>({triangles:model.triangles.slice(body.first_triangle,body.first_triangle+body.triangle_count),body:index,moving:moving.has(body.first_triangle)})):[false,true].map(selected=>({triangles:model.triangles.filter((_,i)=>moving.has(i)===selected),moving:selected}));
   for(const chunk of chunks){if(!chunk.triangles.length)continue;const raw=project.workspace?.find(m=>m.id===model.id)?.part.geometry.mesh;const body=bodies[chunk.body];const rawTriangles=body?raw.triangles.slice(body.first_triangle,body.first_triangle+body.triangle_count):raw?.triangles.filter((_,i)=>moving.has(i)===chunk.moving);const item=this.mesh(raw&&model.transform?{vertices:raw.vertices,triangles:rawTriangles}:{vertices:model.vertices,triangles:chunk.triangles},null,color,true,model.geometry_key?`${model.geometry_key}:${chunk.body??`${chunk.moving}:${model.groups_key}`}`:null,model.transform?.flat());item.reference=true;item.model=model.id;item.body=chunk.body;item.moving=chunk.moving;if(chunk.moving)item.jawMotion=model.jaw_motion}}

  this.triangleCount=this.buffers.reduce((n,b)=>n+b.count/3,0);
  const stockStart=this.buffers.length;
  if(simulation?.mesh)this.stockMesh(simulation.mesh,simulation.surface_roles);
  else if(simulation?.heights){const [nx,ny]=simulation.summary.resolution,[dx,dy]=simulation.summary.cell_size;const mesh={vertices:[],triangles:[]};for(let y=0;y<ny;y++)for(let x=0;x<nx;x++){const z=simulation.heights[y*nx+x],i=mesh.vertices.length;mesh.vertices.push([x*dx,y*dy,z],[(x+1)*dx,y*dy,z],[(x+1)*dx,(y+1)*dy,z],[x*dx,(y+1)*dy,z]);mesh.triangles.push([i,i+1,i+2],[i,i+2,i+3])}this.mesh(mesh,v=>v,[.45,.7,.4])}
  this.stockBuffers=this.buffers.slice(stockStart);
  if(simulation?.patches)this.updateStockPatches(simulation,true);else{this.stockCpu=null;this.stockFrameSource=null}
  const corners=[];for(const z of [-stock.thickness,0])corners.push([0,0,z],[stock.width,0,z],[stock.width,stock.height,z],[0,stock.height,z]);const segments=[];for(let i=0;i<4;i++)segments.push(corners[i],corners[(i+1)%4],corners[i+4],corners[(i+1)%4+4],corners[i],corners[i+4]);this.stockLines=this.lines(project._display?.stock_outline||segments,this.controls.dark?[.9,.7,.3]:[.65,.42,.1]);
  const axis=Math.max(.001,...this.allBounds.max.map((v,i)=>(v-this.allBounds.min[i])*.12));this.axisLength=axis;this.axisBuffers=[this.lines([[0,0,0],[axis,0,0]],[.88,.22,.22]),this.lines([[0,0,0],[0,axis,0]],[.2,.65,.3]),this.lines([[0,0,0],[0,0,axis]],[.2,.42,.9])];const grid=[],extent=Math.max(stock.width,stock.height,...this.allBounds.max.map((v,i)=>v-this.allBounds.min[i])),base=10**Math.floor(Math.log10(extent/12)),step=Math.ceil(extent/12/base)*base,cx=(this.allBounds.min[0]+this.allBounds.max[0])/2,cy=(this.allBounds.min[1]+this.allBounds.max[1])/2,z=this.allBounds.min[2]-.01;for(let i=-10;i<=10;i++){grid.push([cx+i*step,cy-10*step,z],[cx+i*step,cy+10*step,z],[cx-10*step,cy+i*step,z],[cx+10*step,cy+i*step,z])}this.gridLines=this.lines(grid,this.controls.dark?[.16,.21,.26]:[.83,.85,.86]);
 }
 // Worker deltas can outpace painting; retain each strip before scheduling a draw.
 stageStockFrame(frame){
  const sameFrame=this.stockFrameSource===frame,reset=!this.stockCpu||this.stockFrameEpoch!==frame.epoch||this.stockFrameResolution!==frame.resolution||(frame.reset&&!sameFrame);
  if(reset){this.stockCpu=new Map();this.stockDirty=new Set();this.stockReset=true}
  if(!sameFrame)for(const patch of frame.patches){this.stockCpu.set(patch.strip,{vertices:frame.vertices.slice(patch.offset,patch.offset+patch.length),roles:patch.surface_roles});this.stockDirty.add(patch.strip)}
  this.stockFrameSource=frame;this.stockFrameEpoch=frame.epoch;this.stockFrameResolution=frame.resolution;
 }
 updateStockPatches(frame,rebuild=false){
  const remove=item=>{this.release(item);const i=this.buffers.indexOf(item);if(i>=0)this.buffers.splice(i,1)};
  this.stageStockFrame(frame);
  const all=this.stockReset||rebuild||!this.stockPieces.size;if(all){for(const item of this.stockBuffers)remove(item);this.stockBuffers=[];this.stockPieces.clear()}
  const strips=all?this.stockCpu.keys():this.stockDirty;
  for(const strip of strips){
   for(const item of this.stockPieces.get(strip)||[]){remove(item);this.stockBuffers.splice(this.stockBuffers.indexOf(item),1)}
   const {vertices,roles}=this.stockCpu.get(strip),items=[];
   if(!roles){items.push(this.upload(vertices,this.stockColor()))}
   else for(const role of [0,1,2]){const data=[];for(let i=0;i<roles.length;i++)if(roles[i]===role)for(let j=i*18;j<(i+1)*18;j++)data.push(vertices[j]);if(data.length){const item=this.upload(Float32Array.from(data),this.stockColor(role));item.stockRole=role;items.push(item)}}
   this.stockPieces.set(strip,items);this.stockBuffers.push(...items);
  }
  this.stockDirty.clear();this.stockReset=false;
  this.canvas.dataset.stockRoles=[...new Set(this.stockBuffers.map(i=>i.stockRole).filter(v=>v!=null))].sort().join(',');this.canvas.dataset.stockTriangles=String(this.stockBuffers.reduce((n,item)=>n+item.count/3,0));
 }
 updatePath(path,filter){
  const key=filter instanceof Set?[...filter].sort((a,b)=>a-b).join(','):String(filter);
  const visibility=[...(this.controls.hiddenOperations||[])].sort().join(',');if(this.pathSource===path&&this.pathFilter===key&&this.pathVisibility===visibility)return;this.pathVisibility=visibility;if(this.toolPath!==path){this.toolEnvelope=null;this.toolPath=path}this.pathSource=path;this.pathFilter=key;
  const oldPaths=new Set(this.pathBuffers||[]);for(const item of oldPaths)this.release(item);this.buffers=this.buffers.filter(item=>!oldPaths.has(item));this.pathBuffers=[];this.pathBounds=null;
  if(!path)return;this.pathBounds={min:[Infinity,Infinity,Infinity],max:[-Infinity,-Infinity,-Infinity]};const groups=new Map();
  path.moves.forEach((move,index)=>{
   for(const p of [move.from,move.to])for(let i=0;i<3;i++){this.pathBounds.min[i]=Math.min(this.pathBounds.min[i],p[i]);this.pathBounds.max[i]=Math.max(this.pathBounds.max[i],p[i])}
   if(!(filter===null||(filter instanceof Set?filter.has(move.operation):move.operation===filter))||this.controls.hiddenOperations?.has(move.operation))return;
   const key=move.operation+':'+move.rapid;let group=groups.get(key);if(!group){group={operation:move.operation,rapid:move.rapid,points:[],ends:[]};groups.set(key,group);}group.points.push(move.from,move.to);group.ends.push(index+1);
  });
  for(const group of groups.values()){const strategy=this.scene?.operations?.[group.operation]?.strategy;const item=this.lines(group.points,operationRgb(strategy,this.controls.dark));item.operation=group.operation;item.rapid=group.rapid;item.strategy=strategy;item.moveEnds=Uint32Array.from(group.ends);this.pathBuffers.push(item);}
 }
 pathCount(item,completed){let lo=0,hi=item.moveEnds.length;while(lo<hi){const mid=(lo+hi)>>>1;if(item.moveEnds[mid]<=completed)lo=mid+1;else hi=mid;}return lo*2;}
 pathColor(item){return item.moveEnds||item.activePath?operationRgb(item.strategy,this.controls.hoveredOperation===item.operation?.55:this.controls.dark?.2:0):item.color;}

 draw(project,workspace,path,progress,simulation,highlight,wireframe,showStock,filter=null,toolForOperation=null){
  const canvas=this.canvas,w=canvas.clientWidth,h=canvas.clientHeight;if(!w||!h||this.lost)return;
  const dpr=Math.min(devicePixelRatio||1,2,Math.sqrt(4000000/(w*h)));if(!this.gl){if(canvas.width!==Math.floor(w*dpr))canvas.width=Math.floor(w*dpr);if(canvas.height!==Math.floor(h*dpr))canvas.height=Math.floor(h*dpr);}
  if(this.scene!==project||Boolean(this.simulation)!==Boolean(simulation)||(this.simulation!==simulation&&!simulation?.patches))this.rebuild(project,workspace,simulation);else if(this.simulation!==simulation){this.updateStockPatches(simulation);this.simulation=simulation}this.updatePath(path,filter);
  if(this.highlightSource!==highlight){
   for(const item of this.highlightItems||[]){this.release(item);const i=this.buffers.indexOf(item);if(i>=0)this.buffers.splice(i,1)}
   this.highlightItems=[];this.highlightSource=highlight;
   if(highlight&&!highlight.component&&!highlight.movingModel){const triangles=highlight.fill||((highlight.outline||[]).slice(1,-1).map((p,i)=>[highlight.outline[0],p,highlight.outline[i+2]]));if(triangles.length){const vertices=triangles.flat(),mesh={vertices,triangles:triangles.map((_,i)=>[i*3,i*3+1,i*3+2])};const fill=this.mesh(mesh,v=>v,highlight.diagnostic?[1,.12,.16]:highlight.unavailable?[1,.35,.2]:highlight.hover?[.25,.75,1]:[1,.7,.28]);fill.selection=true;this.highlightItems.push(fill)}const edges=this.lines(highlight.segments||highlight.outline.flatMap((p,i,a)=>[p,a[(i+1)%a.length]]),highlight.diagnostic?[1,.05,.12]:highlight.unavailable?[.9,.15,.05]:highlight.hover?[.1,.65,1]:[1,.45,.04]);edges.selection=true;this.highlightItems.push(edges);}
  }

  if(!this.stockLegend){this.stockLegend=document.createElement('div');this.stockLegend.className='stock-legend';this.stockLegend.innerHTML='<span data-role="uncut">Uncut</span><span data-role="rough">Rough-machined</span><span data-role="finish">Finish pass</span>';this.stockLegend.title='Tool-contact history at the selected simulation resolution; not a surface-finish or tolerance measurement.';canvas.parentElement.append(this.stockLegend)}this.stockLegend.hidden=!simulation;
  // Both the model's tip and the old marker use the shared estimated-time cursor.
  const time=path?Math.max(0,Math.min(100,progress))/100*path.seconds:0;
  let completed=0;
  if(path){let lo=0,hi=path.moves.length;while(lo<hi){const mid=(lo+hi)>>>1;if(path.moves[mid].end_seconds<=time)lo=mid+1;else hi=mid}completed=lo}
  if(highlight?.diagnostic&&path?.moves[highlight.move])completed=highlight.move;
  const move=path?.moves[Math.min(completed,path.moves.length-1)];
  const fraction=move?(completed===path.moves.length?1:Math.max(0,Math.min(1,(time-move.start_seconds)/(move.end_seconds-move.start_seconds)))):0;
  const cursor=highlight?.diagnostic?highlight.tip:move?move.from.map((v,i)=>v+(move.to[i]-v)*fraction):null;
  const showCursor=cursor&&(filter===null||(filter instanceof Set?filter.has(move.operation):move.operation===filter));
  canvas.dataset.toolChange=String(!!move?.tool_change);const tool=showCursor&&!move?.tool_change?toolForOperation?.(move.operation):null;this.setTool(tool||null);
  if(tool){if(!this.toolEnvelope)this.toolEnvelope={min:[...tool.min],max:[...tool.max]};else for(let i=0;i<3;i++){this.toolEnvelope.min[i]=Math.min(this.toolEnvelope.min[i],tool.min[i]);this.toolEnvelope.max[i]=Math.max(this.toolEnvelope.max[i],tool.max[i])}}
  // Only explicit Fit changes framing. Playback, tool changes and orbit must not refit.
  let frame=this.includeReferences?this.allBounds:this.bounds;
  if(this.fitTarget&&!this.focusBounds){const m=workspace.find(m=>m.id===this.fitTarget.model),b=project.workspace?.find(m=>m.id===this.fitTarget.model)?.part.geometry.bodies?.[this.fitTarget.body];if(m){const indices=b?m.triangles.slice(b.first_triangle,b.first_triangle+b.triangle_count).flat():null;const points=indices?indices.map(i=>m.vertices[i]):m.vertices;frame={min:[Infinity,Infinity,Infinity],max:[-Infinity,-Infinity,-Infinity]};this.focusBounds=frame;for(const p of points)for(let i=0;i<3;i++){frame.min[i]=Math.min(frame.min[i],p[i]);frame.max[i]=Math.max(frame.max[i],p[i])}}}
  frame=this.focusBounds||frame;
  const bounds={min:frame.min.map((v,i)=>Math.min(v,((this.includeReferences?this.pathBounds:null)?.min[i]??v)+((this.includeReferences?this.toolEnvelope:null)?.min[i]??0))),max:frame.max.map((v,i)=>Math.max(v,((this.includeReferences?this.pathBounds:null)?.max[i]??v)+((this.includeReferences?this.toolEnvelope:null)?.max[i]??0)))};
  for(const p of this.annotationPoints||[])for(let i=0;i<3;i++){bounds.min[i]=Math.min(bounds.min[i],p[i]);bounds.max[i]=Math.max(bounds.max[i],p[i])}
  const center=this.cameraFrame?.center||bounds.min.map((v,i)=>(v+bounds.max[i])/2),radius=Math.max(.001,Math.hypot(...bounds.max.map((v,i)=>v-bounds.min[i]))/2);
  const cy=Math.cos(this.yaw),sy=Math.sin(this.yaw),ce=Math.cos(this.elevation),se=Math.sin(this.elevation);const right=[-sy,cy,0],up=[-se*cy,-se*sy,ce],depth=[ce*cy,ce*sy,se];const dot=(a,b)=>a.reduce((n,x,i)=>n+x*b[i],0);
  let ex=0,ey=0;for(let mask=0;mask<8;mask++){const v=center.map((x,i)=>(mask&(1<<i)?bounds.max[i]:bounds.min[i])-x);ex=Math.max(ex,Math.abs(dot(v,right)));ey=Math.max(ey,Math.abs(dot(v,up)))}const margin=Math.min(this.annotationPoints?.length?100:40,Math.min(w,h)*0.4);
  const fitScale=Math.min((w-margin)/(2*Math.max(.001,ex)),(h-margin)/(2*Math.max(.001,ey)));
  if(!this.cameraFrame)this.cameraFrame={center,scale:fitScale};
  else if(this.lastLayoutOrientation!==undefined&&this.layoutOrientation!==this.lastLayoutOrientation){
   // Adapt the base scale to the rotated viewport without resetting orbit, zoom
   // or the user's chosen framing centre. Panel toggles do not trigger this.
   const ratio=fitScale/this.cameraFrame.scale;
   this.cameraFrame.scale=fitScale;
   if(this.fixedScale!==null&&this.fixedScale!==undefined)this.fixedScale*=ratio;
   this.pan=this.pan.map(v=>v*ratio);
  }
  this.lastLayoutOrientation=this.layoutOrientation;
  const scale=(this.fixedScale??this.cameraFrame.scale)*this.zoom;this.viewScale=scale;
  // Software picking also starts in front of distant references when fitting the part.
  const rayDistance=Math.max(radius*4,...[this.allBounds,this.pathBounds].filter(b=>b&&b.min.every(Number.isFinite)&&b.max.every(Number.isFinite)).map(b=>Math.hypot(...center.map((c,i)=>Math.max(Math.abs(b.min[i]-c),Math.abs(b.max[i]-c))))+radius));
  this.pickRay=(x,y)=>{const u=(x-canvas.clientWidth/2-this.pan[0])/scale,v=(canvas.clientHeight/2+this.pan[1]-y)/scale,distance=this.gl?this.three.cameraDistance:rayDistance;return {origin:center.map((c,i)=>c+u*right[i]+v*up[i]+depth[i]*distance),direction:depth.map(c=>-c)}};
  if(!this.axisWidget){this.axisWidget=document.createElement('div');this.axisWidget.className='scene-axis-widget';this.axisWidget.setAttribute('aria-label','Work coordinate axes in millimetres');this.canvas.parentElement.append(this.axisWidget)}this.axisWidget.hidden=!this.controls.axes;
  const axisKey=`${this.yaw}:${this.elevation}:${this.controls.dark}`;if(this.axisKey!==axisKey){this.axisKey=axisKey;this.axisWidget.innerHTML=`<svg viewBox="0 0 82 82" role="img" aria-label="3D coordinate axes">${['X','Y','Z'].map((label,i)=>{const x=41+right[i]*27,y=41-up[i]*27;return `<path d="M41 41L${x} ${y}" stroke="${['#df3c3c','#278d48','#2879d4'][i]}" stroke-width="2"/><text x="${x+2}" y="${y-2}" fill="${['#df3c3c','#278d48','#2879d4'][i]}" font-size="11">${label}</text>`}).join('')}<text x="4" y="78" fill="${this.controls.dark?'#cad9e4':'#435b6c'}" font-size="9">Work · mm</text></svg>`;}
  const projectPoint=p=>{const v=p.map((x,i)=>x-center[i]);return [canvas.clientWidth/2+this.pan[0]+dot(v,right)*scale,canvas.clientHeight/2+this.pan[1]-dot(v,up)*scale,dot(v,depth)]};
  if(this.screenAnchor){const {point,screenPoint}=this.screenAnchor,current=projectPoint(point);this.pan[0]+=screenPoint[0]-current[0];this.pan[1]+=screenPoint[1]-current[1];this.screenAnchor=null}
  this.projectWorld=projectPoint;
  const jawOffset=item=>{if(!item.jawMotion)return [0,0,0];if(item.jawMotion.start===null)item.jawMotion.start=performance.now();const fraction=Math.max(0,1-(performance.now()-item.jawMotion.start)/450);if(fraction>0)this.requestDraw();return item.jawMotion.from.map(v=>v*fraction)};
  const visible=this.buffers.filter(item=>(!item.setupStock||showStock)&&(item!==this.stockLines||showStock)&&(item!==this.gridLines||this.controls.grid)&&(!this.axisBuffers.includes(item)||this.controls.axes)&&(!item.moveEnds||this.controls.paths!==false)&&(!item.rapid||this.controls.rapids)).sort((a,b)=>(a.lines?2:a.selection?1:0)-(b.lines?2:b.selection?1:0));
  if(showCursor&&fraction>0&&fraction<1&&!move.tool_change&&this.controls.paths!==false&&(!move.rapid||this.controls.rapids)&&!this.controls.hiddenOperations?.has(move.operation)){
   // Transform one reusable segment from the move start to the current tip.
   const segment=this.activeSegment??=this.upload(Float32Array.of(0,0,0,0,0,0,1,0,0,0,0,0),[0,0,0],true,false);
   segment.activePath=true;segment.operation=move.operation;segment.strategy=project.operations?.[move.operation]?.strategy;segment.rapid=move.rapid;
   if(this.gl){
    const delta=cursor.map((value,i)=>value-move.from[i]);
    segment.matrix=[...delta,0,0,1,0,0,0,0,1,0,...move.from,1];
   }else{segment.data.set(move.from,0);segment.data.set(cursor,6)}
   visible.push(segment);
  }
  const toolColor=item=>highlight?.diagnostic&&(!highlight.section||highlight.section===item.section)?[1,.11,.14]:item.color;
  if(this.gl){
   const items=visible.map(item=>{item.drawOffset=jawOffset(item);item.drawColor=(highlight?.component&&highlight.component.model===item.model&&(highlight.component.body===undefined||highlight.component.body===item.body)||highlight?.movingModel===item.model&&item.moving)?[1,.7,.28]:this.pathColor(item);item.wireframe=wireframe&&!item.lines;item.drawCount=item.moveEnds?this.pathCount(item,completed):item.count;return item});
   if(tool)for(const item of this.toolBuffers){item.drawOffset=cursor;item.drawColor=toolColor(item);item.wireframe=false;item.drawCount=item.count;items.push(item)}
   if(showCursor&&!tool){if(!this.cursorItem)this.cursorItem={three:this.three.marker(),lines:true,color:[1,.35,.08],count:1};this.cursorItem.drawOffset=cursor;this.cursorItem.drawColor=this.cursorItem.color;this.cursorItem.drawCount=1;items.push(this.cursorItem)}
   this.three.render(items,{width:w,height:h,dpr,center,depth,up,scale,pan:this.pan,radius,dark:this.controls.dark});canvas.dataset.renderer='webgl';canvas.dataset.engine='three';canvas.dataset.geometryUploads=String(this.three.uploads);canvas.dataset.geometryCacheHits=String(this.three.hits);canvas.dataset.geometryBytes=String(this.three.cacheBytes);
  }else if(this.ctx){
   const ctx=this.ctx;ctx.setTransform(dpr,0,0,dpr,0,0);ctx.fillStyle=this.controls.dark?'#0e171f':'#f2f5f6';ctx.fillRect(0,0,w,h);const faces=[];
   // Project every preview segment without temporary arrays per endpoint. The
   // software renderer still draws every segment; geometry and playback stay exact.
   const originX=canvas.clientWidth/2+this.pan[0],originY=canvas.clientHeight/2+this.pan[1];
   const drawLine=item=>{const line=new Path2D();const count=item.moveEnds?this.pathCount(item,completed):item.count;const points=item.data;
    for(let i=0;i<count*6;i+=6){
     const x=points[i]-center[0],y=points[i+1]-center[1],z=points[i+2]-center[2];
     const px=originX+(x*right[0]+y*right[1]+z*right[2])*scale,py=originY-(x*up[0]+y*up[1]+z*up[2])*scale;
     if(i%12===0)line.moveTo(px,py);else line.lineTo(px,py);
    }
    ctx.strokeStyle=`rgb(${this.pathColor(item).map(v=>Math.round(v*255)).join(',')})`;ctx.globalAlpha=item.rapid?.45:1;ctx.stroke(line);ctx.globalAlpha=1;
   };
   if(visible.includes(this.gridLines))drawLine(this.gridLines);
   for(const item of visible){if(item.lines)continue;const motion=jawOffset(item);const stride=1;for(let i=0;i<item.count;i+=3*stride){const p=[0,1,2].map(j=>projectPoint(Array.from(item.data.subarray((i+j)*6,(i+j)*6+3),(v,k)=>v+motion[k])));faces.push({p,color:(highlight?.component&&highlight.component.model===item.model&&(highlight.component.body===undefined||highlight.component.body===item.body)||highlight?.movingModel===item.model&&item.moving)?[1,.7,.28]:item.color,reference:item.reference,z:p.reduce((n,v)=>n+v[2],0)/3})}}
   if(tool)for(const item of this.toolBuffers)for(let i=0;i<item.count;i+=3){const p=[0,1,2].map(j=>projectPoint(Array.from(item.data.subarray((i+j)*6,(i+j)*6+3),(v,k)=>v+cursor[k])));faces.push({p,color:toolColor(item),z:p.reduce((n,v)=>n+v[2],0)/3,tool:true})}
   faces.sort((a,b)=>a.z-b.z);for(const face of faces){ctx.beginPath();face.p.forEach((v,i)=>i?ctx.lineTo(v[0],v[1]):ctx.moveTo(v[0],v[1]));ctx.closePath();ctx.fillStyle=`rgb(${face.color.map(v=>Math.round(v*200)).join(',')})`;if(wireframe&&!face.tool)ctx.stroke();else{ctx.fill();if(!face.tool){ctx.strokeStyle=ctx.fillStyle;ctx.lineJoin='round';ctx.lineWidth=1;ctx.stroke();ctx.lineJoin='miter'}}}
   for(const item of visible.filter(x=>x.lines&&x!==this.gridLines))drawLine(item);
   if(showCursor&&!tool){const p=projectPoint(cursor);ctx.fillStyle='#e65100';ctx.beginPath();ctx.arc(p[0],p[1],4,0,Math.PI*2);ctx.fill()}
   canvas.dataset.renderer='canvas';
  }else this.onStatus('Graphics are unavailable in this browser. Enable graphics acceleration and reload.',true);
  canvas.dataset.issueSection=highlight?.diagnostic?(highlight.section||'tool'):'';
  canvas.dataset.selectionCopies=String((this.highlightItems||[]).filter(b=>!b.lines).reduce((n,b)=>n+b.count/3,0));canvas.dataset.referenceTriangles=String(this.buffers.filter(b=>b.reference).reduce((n,b)=>n+b.count/3,0));canvas.dataset.displayProgress=String(progress);canvas.dataset.cuttingDiameter=tool?String(tool.cutting_diameter):'';canvas.dataset.triangles=String(this.triangleCount);canvas.dataset.zoom=String(this.zoom);canvas.dataset.yaw=String(this.yaw);
  canvas.dataset.markerVisible=String(!!showCursor&&!tool);canvas.dataset.toolTriangles=String((this.toolBuffers||[]).reduce((n,item)=>n+item.count/3,0));canvas.dataset.toolId=tool?String(tool.library_id??'legacy'):'';canvas.dataset.toolTip=showCursor?cursor.join(','):'';canvas.dataset.toolOperation=showCursor?String(move.operation):'';
  return {toolChange:!!move?.tool_change,changePositionKnown:move?.change_position_known,timelineOperation:move?.operation??null,triangles:this.triangleCount,fallback:!this.gl,projectPoint,camera:depth,operation:showCursor?move.operation:null,tool};
 }
}

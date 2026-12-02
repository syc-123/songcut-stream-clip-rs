(function (root) {
  "use strict";
  let schema = {themes:{}};
  const identity = () => ({x:0,y:0,scale:1,visible:true});
  const finite = (v, fallback) => Number.isFinite(Number(v)) ? Number(v) : fallback;
  const clamp = (v, low, high) => Math.min(high, Math.max(low, v));
  function setSchema(value) { schema = value; }
  function groups(theme) { return schema.themes[theme] || {}; }
  /** One element's saved settings, completed with defaults from the schema.
   *  Every element: x, y (offset px), scale, visible. Resizable elements (流光播放器)
   *  also: width, height (px of the element area), font ("" = default) and sizes
   *  (px per text, keyed like schema "texts"). */
  function normalizeTransform(def, saved) {
    saved = saved && typeof saved === "object" ? saved : {};
    const t = {x:clamp(finite(saved.x,0),-1920,1920), y:clamp(finite(saved.y,0),-1920,1920),
      scale:clamp(finite(saved.scale,1),.25,2), visible:saved.visible !== false};
    if (def.resizable) {
      t.width = clamp(finite(saved.width, def.width), 20, 3840);
      t.height = clamp(finite(saved.height, def.height), 20, 2160);
    }
    if (def.texts) {
      t.font = typeof saved.font === "string" ? saved.font.slice(0, 100) : "";
      t.sizes = {};
      // Before an element had options, its saved sizes meant something else (schema "legacySizes").
      const legacy = def.options && saved.options == null ? def.legacySizes || {} : {};
      for (const [key, text] of Object.entries(def.texts)) {
        const value = finite(saved.sizes?.[key], NaN);
        t.sizes[key] = clamp(Number.isFinite(value) ? value * (legacy[key] || 1) : text.size, 6, 300);
      }
    }
    if (def.options) {
      t.options = {};
      for (const [key, option] of Object.entries(def.options)) {
        const value = saved.options?.[key];
        t.options[key] = option.type === "boolean" ? (value === undefined ? option.default : value !== false)
          : clamp(finite(value, option.default), option.min, option.max);
      }
    }
    return t;
  }
  function normalizeLayouts(value) {
    const result = {};
    for (const [theme, defs] of Object.entries(schema.themes)) {
      result[theme] = {};
      for (const [id, def] of Object.entries(defs)) {
        let saved = value?.[theme]?.[id] || {};
        if (theme === "vinyl-player" && id === "arm" && value?.[theme]?.arm == null && result[theme].cover) {
          const cover = result[theme].cover, origin = defs.cover, arm = defs.arm;
          saved = {x:cover.x+(origin.x-arm.x)*(1-cover.scale), y:cover.y+(origin.y-arm.y)*(1-cover.scale), scale:cover.scale, visible:cover.visible};
        }
        result[theme][id] = normalizeTransform(def, saved);
      }
    }
    return result;
  }
  /** True when an element differs from its default placement / size / text settings. */
  function isCustom(theme, id, t) {
    const def = groups(theme)[id]; if (!def || !t) return false;
    const base = normalizeTransform(def, {});
    return JSON.stringify(normalizeTransform(def, t)) !== JSON.stringify(base);
  }
  function hasCustomLayout(project) {
    return Object.keys(groups(project.theme)).some(id => isCustom(project.theme, id, project.layouts?.[project.theme]?.[id]));
  }
  /** Element area in unscaled canvas coordinates (drawing happens in this space). */
  function box(project, id) {
    const def = groups(project.theme)[id], t = transform(project, id);
    if (!def) return {x:0, y:0, width:1920, height:1080};
    return {x:def.x, y:def.y, width:t.width ?? def.width, height:t.height ?? def.height};
  }
  function fontOf(project, id) {
    const def = groups(project.theme)[id] || {};
    return transform(project, id).font || def.font || "Microsoft YaHei";
  }
  function textSize(project, id, key) {
    const def = groups(project.theme)[id] || {};
    return transform(project, id).sizes?.[key] ?? def.texts?.[key]?.size ?? 16;
  }
  /** CSS font string for canvas text in an element's chosen font. */
  function optionOf(project, id, key) {
    const def = groups(project.theme)[id] || {};
    return transform(project, id).options?.[key] ?? def.options?.[key]?.default;
  }
  function cssFont(project, id, key, weight = 400, scale = 1) {
    const family = fontOf(project, id).replace(/["\\]/g, "");
    const fallback = groups(project.theme)[id]?.font === "Consolas" ? "Consolas, monospace" : "'Microsoft YaHei','Noto Sans CJK SC',sans-serif";
    return `${weight} ${textSize(project, id, key) * scale}px "${family}", ${fallback}`;
  }
  function transform(project, id) { return project.layouts?.[project.theme]?.[id] || identity(); }
  function mapPoint(project, id, point) {
    const b=groups(project.theme)[id]; if (!b) return point;
    const t=transform(project,id);
    return {x:b.x+t.x+(point.x-b.x)*t.scale, y:b.y+t.y+(point.y-b.y)*t.scale};
  }
  function unmapPoint(project, id, point) {
    const b=groups(project.theme)[id]; if (!b) return point;
    const t=transform(project,id);
    return {x:b.x+(point.x-b.x-t.x)/t.scale, y:b.y+(point.y-b.y-t.y)/t.scale};
  }
  function bounds(project,id) {
    const b=box(project,id),t=transform(project,id);
    return {x:b.x+t.x,y:b.y+t.y,width:b.width*t.scale,height:b.height*t.scale};
  }
  function hitTest(project,point) {
    for (const id of Object.keys(groups(project.theme)).reverse()) {
      if (!transform(project,id).visible) continue;
      const b=bounds(project,id);
      if(point.x>=b.x&&point.y>=b.y&&point.x<=b.x+b.width&&point.y<=b.y+b.height) return id;
    }
    return null;
  }
  function drawGroup(ctx,project,id,draw) {
    const def=groups(project.theme)[id]; if(!def) return draw();
    const t=transform(project,id); if(!t.visible) return;
    const b=box(project,id);
    ctx.save();
    try {
      ctx.translate(b.x+t.x,b.y+t.y);ctx.scale(t.scale,t.scale);ctx.translate(-b.x,-b.y);
      // Resizable elements never paint outside their area (unless the schema says clip: false).
      if(def.resizable&&def.clip!==false){ctx.beginPath();ctx.rect(b.x,b.y,b.width,b.height);ctx.clip();}
      draw(box(project,id));
    }
    finally {ctx.restore();}
  }
  function attach({canvas,getProject,onChange,isLocked}) {
    const $=id=>document.getElementById(id), overlay=$("layout-overlay"),toggle=$("layout-edit"), panel=$("layout-panel"), select=$("layout-group");
    const fields={x:$("layout-x"),y:$("layout-y"),scale:$("layout-scale"),visible:$("layout-visible"),width:$("layout-width"),height:$("layout-height")};
    const sizeFields=$("layout-size-fields"),textFields=$("layout-text-fields"),fontSelect=$("layout-font"),sizesBox=$("layout-text-sizes"),optionsBox=$("layout-text-options");
    let selected="cover",lastTheme="",editing=false,drag=null,lastSignature="",fonts=[],textSignature="",sizeInputs={},optionInputs={};
    const presetStore=root.SongcutLayoutPresets.createPresetStore(localStorage,(theme,value)=>normalizeLayouts({[theme]:value})[theme],['flow-player','vinyl-player','hydrogen-player','immersive-lyrics','turntable-player']);
    const presetStatus=$("preset-status"),presetList=$("preset-list");
    const presetMessage=message=>{presetStatus.textContent=message;};
    function refreshPresets() {
      try {
        const current=presetList.value, entries=presetStore.list(getProject().theme);
        presetList.replaceChildren(...entries.map(item=>{const o=document.createElement('option');o.value=item.name;o.textContent=item.name;return o;}));
        if(entries.some(item=>item.name===current))presetList.value=current;
        $("preset-apply").disabled=!entries.length||isLocked();$("preset-delete").disabled=!entries.length||isLocked();
      } catch(error) {presetMessage('无法读取布局预设：'+error.message);}
    }

    const point=e=>{const r=canvas.getBoundingClientRect();return {x:(e.clientX-r.left)*canvas.width/r.width,y:(e.clientY-r.top)*canvas.height/r.height};};
    function update(changes) {
      if(isLocked()) return;
      const p=getProject();p.layouts=normalizeLayouts(p.layouts);
      p.layouts[p.theme][selected]={...p.layouts[p.theme][selected],...changes};
      p.layouts=normalizeLayouts(p.layouts);refresh();onChange();
    }
    function refresh() {
      const p=getProject(),defs=groups(p.theme),supported=Object.keys(defs).length>0,locked=isLocked();
      toggle.disabled=!supported||locked;toggle.textContent=editing?"完成排版":"编辑排版";toggle.setAttribute("aria-pressed",String(editing));
      panel.classList.toggle("hidden",!supported);$("layout-unavailable").classList.toggle("hidden",supported);
      if(lastTheme!==p.theme) {
        select.replaceChildren(...Object.entries(defs).map(([id,d])=>{const o=document.createElement("option");o.value=id;o.textContent=d.label;return o;}));
        if(!defs[selected]) selected=Object.keys(defs)[0]||"cover";
        lastTheme=p.theme;lastSignature="";refreshPresets();
      }
      select.value=selected;
      overlay.setAttribute("viewBox",`0 0 ${canvas.width} ${canvas.height}`);   // 16:9 or 9:16
      overlay.classList.toggle("hidden",!editing||!supported||locked);
      if(!supported) return;
      const t=transform(p,selected),def=defs[selected]||{};
      for(const [key,input] of Object.entries(fields)) {
        input.disabled=locked;
        if(key==="visible")input.checked=t.visible;
        else if(t[key]===undefined)continue;
        else if(document.activeElement!==input) input.value=String(Math.round((key==="scale"?t[key]*100:t[key])*10)/10);
      }
      sizeFields.hidden=!def.resizable;
      refreshTextFields(p,def,t,locked);
      const sig=JSON.stringify([p.theme,p.layouts,selected,editing,locked]);if(sig===lastSignature)return;lastSignature=sig;
      overlay.replaceChildren();
      if(!editing||locked)return;
      const ns="http://www.w3.org/2000/svg";
      const rect=(b,cls)=>{const el=document.createElementNS(ns,"rect");for(const k of ["x","y","width","height"])el.setAttribute(k,b[k]);el.setAttribute("class",cls);overlay.append(el);return el;};
      for(const id of Object.keys(defs)){
        if(!transform(p,id).visible&&id!==selected)continue;
        const b=bounds(p,id);rect(b,id===selected?"layout-selection":"layout-outline");
        if(id===selected){
          const label=document.createElementNS(ns,"text");label.setAttribute("x",Math.max(5,b.x+7));label.setAttribute("y",Math.max(30,b.y-10));label.textContent=defs[id].label+(t.visible?"":"（已隐藏）");overlay.append(label);
          const handle=rect({x:b.x+b.width-15,y:b.y+b.height-15,width:30,height:30},"layout-handle");handle.dataset.handle="resize";
        }
      }
    }
    function fontLabel(family){return fonts.find(f=>f.family===family)?.label||family;}
    /** Font dropdown and one size input per text of the selected element. */
    function refreshTextFields(p,def,t,locked) {
      textFields.hidden=!def.texts;
      if(!def.texts)return;
      const signature=JSON.stringify([p.theme,selected,fonts.length,t.font]);
      if(signature!==textSignature){
        textSignature=signature;
        const options=[["","默认（"+fontLabel(def.font)+"）"],...fonts.map(f=>[f.family,f.label===f.family?f.family:`${f.label}（${f.family}）`])];
        if(t.font&&!fonts.some(f=>f.family===t.font))options.push([t.font,t.font+"（本机未安装）"]);
        fontSelect.replaceChildren(...options.map(([value,text])=>{const o=document.createElement("option");o.value=value;o.textContent=text;return o;}));
        sizeInputs={};optionInputs={};
        sizesBox.replaceChildren(...Object.entries(def.texts).map(([key,text])=>{
          const label=document.createElement("label"),input=document.createElement("input");
          label.append(text.label+" ",Object.assign(document.createElement("small"),{textContent:"px"}),input);
          Object.assign(input,{type:"number",min:"6",max:"300",step:"1"});input.dataset.text=key;
          input.addEventListener("input",()=>{
            if(input.value===""||!input.validity.valid)return;
            const current=transform(getProject(),selected);update({sizes:{...current.sizes,[key]:Number(input.value)}});
          });
          sizeInputs[key]=input;return label;
        }));
        optionsBox.replaceChildren(...Object.entries(def.options||{}).map(([key,option])=>{
          const label=document.createElement("label"),input=document.createElement("input");input.dataset.option=key;
          if(option.type==="boolean"){
            label.className="layout-visible-label";input.type="checkbox";label.append(input," "+option.label);
            input.addEventListener("change",()=>{const current=transform(getProject(),selected);update({options:{...current.options,[key]:input.checked}});});
          } else {
            Object.assign(input,{type:"number",min:String(option.min),max:String(option.max),step:"1"});
            label.append(option.label+" ",Object.assign(document.createElement("small"),{textContent:"%"}),input);
            input.addEventListener("input",()=>{
              if(input.value===""||!input.validity.valid)return;
              const current=transform(getProject(),selected);update({options:{...current.options,[key]:Number(input.value)}});
            });
          }
          optionInputs[key]=input;return label;
        }));
      }
      fontSelect.value=t.font||"";fontSelect.disabled=locked;
      for(const [key,input] of Object.entries(sizeInputs)){input.disabled=locked;if(document.activeElement!==input)input.value=String(t.sizes?.[key]??def.texts[key].size);}
      for(const [key,input] of Object.entries(optionInputs)){
        input.disabled=locked;const value=t.options?.[key]??def.options[key].default;
        if(input.type==="checkbox")input.checked=!!value;else if(document.activeElement!==input)input.value=String(value);
      }
    }
    /** Installed fonts from the local service: [{family, label}]. */
    function setFonts(list){fonts=Array.isArray(list)?list:[];textSignature="";refresh();}
    fontSelect.addEventListener("change",()=>update({font:fontSelect.value}));
    $("preset-save").addEventListener("click",()=>{
      if(isLocked())return;try{const p=getProject();presetStore.save(p.theme,$("preset-name").value,p.layouts[p.theme]);refreshPresets();presetList.value=$("preset-name").value.trim();presetMessage("已保存本主题布局预设。");}catch(error){presetMessage(error.message);}
    });
    $("preset-apply").addEventListener("click",()=>{
      if(isLocked())return;try{const p=getProject(),item=presetStore.list(p.theme).find(x=>x.name===presetList.value);if(!item)throw new Error("请先选择预设。");p.layouts=normalizeLayouts(p.layouts);p.layouts[p.theme]=item.layout;refresh();onChange();presetMessage("已应用布局预设。");}catch(error){presetMessage(error.message);}
    });
    $("preset-delete").addEventListener("click",()=>{
      if(isLocked()||!presetList.value)return;const name=presetList.value;if(!window.confirm(`删除预设“${name}”？`))return;
      try{presetStore.remove(getProject().theme,name);refreshPresets();presetMessage("已删除预设。");}catch(error){presetMessage(error.message);}
    });
    $("preset-export").addEventListener("click",()=>{
      try{const blob=new Blob([presetStore.exportJSON()],{type:'application/json'}),url=URL.createObjectURL(blob),link=document.createElement('a');link.href=url;link.download='歌切布局预设.json';document.body.append(link);link.click();link.remove();setTimeout(()=>URL.revokeObjectURL(url),30000);presetMessage("已导出全部布局预设。");}catch(error){presetMessage(error.message);}
    });
    $("preset-import").addEventListener("change",async e=>{
      const input=e.target,file=input.files?.[0];if(!file)return;
      try{if(file.size>1024*1024)throw new Error("预设文件超过 1 MB。");const result=presetStore.importJSON(await file.text());refreshPresets();presetMessage(`已导入 ${result.added} 个预设，跳过 ${result.skipped} 个同名预设。`);}catch(error){presetMessage("导入失败："+error.message);}finally{input.value='';}
    });
    toggle.addEventListener("click",()=>{editing=!editing;drag=null;refresh();});
    select.addEventListener("change",()=>{selected=select.value;refresh();});
    fields.visible.addEventListener("change",()=>update({visible:fields.visible.checked}));
    for(const key of ["x","y","scale","width","height"])fields[key].addEventListener("input",()=>{
      if(fields[key].value===""||!fields[key].validity.valid)return;
      update({[key]:Number(fields[key].value)/(key==="scale"?100:1)});
    });
    $("layout-reset-one").addEventListener("click",()=>update(identity()));
    $("layout-reset-theme").addEventListener("click",()=>{
      if(isLocked())return;const p=getProject();p.layouts=normalizeLayouts(p.layouts);delete p.layouts[p.theme];p.layouts=normalizeLayouts(p.layouts);refresh();onChange();
    });
    overlay.addEventListener("pointerdown",e=>{
      if(!editing||isLocked()||e.button!==0)return;const p=getProject(),pt=point(e);
      const resize=e.target.dataset.handle==="resize";
      const id=resize?selected:hitTest(p,pt);if(!id)return;selected=id;
      drag={id:e.pointerId,start:pt,resize,original:{...transform(p,id)}};overlay.setPointerCapture(e.pointerId);e.preventDefault();refresh();
    });
    overlay.addEventListener("pointermove",e=>{
      if(!drag||drag.id!==e.pointerId||isLocked())return;
      const pt=point(e),d=drag,def=groups(getProject().theme)[selected];
      if(d.resize){const dx=pt.x-d.start.x,dy=pt.y-d.start.y;update({scale:d.original.scale+(dx*def.width+dy*def.height)/(def.width**2+def.height**2)});}
      else update({x:d.original.x+pt.x-d.start.x,y:d.original.y+pt.y-d.start.y});
    });
    const finish=e=>{if(drag?.id===e.pointerId){drag=null;if(overlay.hasPointerCapture(e.pointerId))overlay.releasePointerCapture(e.pointerId);onChange();}};
    overlay.addEventListener("pointerup",finish);overlay.addEventListener("pointercancel",finish);overlay.addEventListener("lostpointercapture",()=>{drag=null;});
    refresh();return {refresh,setFonts,editing:()=>editing&&Object.keys(groups(getProject().theme)).length>0};
  }
  const api={setSchema,groups,normalizeLayouts,normalizeTransform,isCustom,hasCustomLayout,transform,box,fontOf,textSize,optionOf,cssFont,mapPoint,unmapPoint,bounds,hitTest,drawGroup,attach};
  root.SongcutLayout=api;if(typeof module!=="undefined"&&module.exports)module.exports=api;
})(typeof window!=="undefined"?window:globalThis);

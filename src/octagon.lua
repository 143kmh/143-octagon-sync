-- Octagon Lite / UE4SS 4.0.0. Installer replaces the path literal.
local dir = __OCTAGON_DIR__
local function valid(o) return o and o:IsValid() end
local function same(a,b) return valid(a) and valid(b) and a:GetAddress()==b:GetAddress() end
local function localHUD(h,gi)
    if not valid(gi) or gi["Offline Mode?"]~=true or not valid(h)
        or not h:IsInViewport() or not same(h:GetOuter(),gi) then return false end
    local owner=h:GetOwningPlayer()
    return valid(owner) and owner:IsLocalController()
end
-- EndSession is also called on resets. Only sample the final score once
-- the same HUD actually displays the results widget.
local pending,seq=nil,0
local function str(v)
    if type(v)=="string" then return v end
    if not v then return "" end
    return v:ToString()
end
local function task(h,gi)
    local a=str(h["Current Workshop Scenario ID"]):match("^%s*([1-9]%d*)%s*$")
    local b=str(gi.ScenarioWSID):match("^%s*([1-9]%d*)%s*$")
    if a and b and a~=b then return nil end
    local name=str(h.ScenarioName)
    if name=="" then name=str(gi.ScenarioName) end
    return a or b,name:gsub("[%c]"," "):sub(1,220)
end
local function onEnd(context)
    pending=nil
    local h=context:get()
    local gi=FindFirstOf("Main_GI_C")
    if not localHUD(h,gi) then return end
    local id,name=task(h,gi)
    local seconds=h["Time Elapsed"]
    if not id or type(seconds)~="number" or seconds<1 then return end
    pending={hud=h:GetAddress(),id=id,name=name,seconds=math.floor(seconds),
        mode=gi["Is Ranked?"] and "ranked" or "normal",at=os.time()}
end
local function collect(h,gi)
    local p=pending
    if not p then return end
    if os.time()-p.at>5 or p.hud~=h:GetAddress() then pending=nil; return end
    local result=h.End_Session
    if not same(h.Secondary_Widget_WS:GetActiveWidget(),result) then return end
    local vis=result:GetVisibility()
    if vis~=0 and vis~=3 and vis~=4 then return end
    local id=task(h,gi)
    if id~=p.id then return end
    local score=h.FinalScore
    if type(score)~="number" or score<=0 or score~=score or score==math.huge then return end
    pending=nil
    local f=io.open(dir.."/active.txt","r")
    if not f then return end
    local stamp,key=(f:read("*l") or ""):match("^(%d+) (%x+)$")
    local slot,rev
    for line in f:lines() do
        local wid,s,r=line:match("^(%d+) (%d+) (%d+)$")
        if wid==id then slot,rev=s,r end
    end
    f:close()
    if not slot or not stamp or math.abs(os.time()-tonumber(stamp))>90 then return end
    seq=seq+1
    local out=assert(io.open(dir.."/"..key..".runs","ab"))
    local value=string.format("%.9f",score):gsub(",","."):gsub("0+$",""):gsub("%.$","")
    out:write(string.format("%d\t%d\t%s\t%s\t%s\t%s\t%s\t%d\t%s\n",p.at,seq,id,slot,rev,p.mode,value,p.seconds,p.name))
    out:close()
end
local function path(o) return o:GetFullName():match("^%S+ (.+)$") end
local function child(o,menu)
    if not valid(o) then return false end
    local prefix=path(menu)..".WidgetTree."
    return path(o):sub(1,#prefix)==prefix
end
local label,hooked,previous,reported
local function detach()
    if valid(label) then label:RemoveFromParent() end
    label,previous=nil,nil
end
local function update()
    local gi=FindFirstOf("Main_GI_C")
    if not valid(gi) or gi["Offline Mode?"]~=true then return detach() end
    local h
    for _,candidate in ipairs(FindAllOf("T_HUD_C") or {}) do
        if localHUD(candidate,gi) then
            if h then return detach() end
            h=candidate
        end
    end
    if not h then return detach() end
    if not hooked then
        RegisterHook("/Game/Aimbeast/UI/HUD/T_HUD.T_HUD_C:EndSession",function(context)
            local ok,why=pcall(onEnd,context)
            if not ok then print("[143 Lite] "..tostring(why)) end
        end)
        hooked=true
        for _,event in ipairs({"ResetSession","StartSession"}) do
            RegisterHook("/Game/Aimbeast/UI/HUD/T_HUD.T_HUD_C:"..event,function() pending=nil end)
        end
    end
    collect(h,gi)
    local p=h.Pause_Menu
    if not h["IsPauseMenuOpen?"](h) or not child(p,h)
        or not same(h.Secondary_Widget_WS:GetActiveWidget(),p)
        or not child(p.Resume_Btn,p) then return detach() end
    local box=p.Resume_Btn:GetParent():GetParent()
    if not child(box,p) or box:GetClass():GetFName():ToString()~="VerticalBox" then return detach() end
    if not valid(label) or not same(label:GetParent(),box) then
        detach()
        local tree=StaticFindObject(path(p)..".WidgetTree")
        if not valid(tree) then return end
        label=StaticConstructObject(StaticFindObject("/Script/UMG.TextBlock"),tree)
        if not valid(label) then return end
        label:SetVisibility(4)
        box:AddChild(label)
    end
    local status="OFFLINE"
    local f=io.open(dir.."/status.txt","r")
    if f then
        local line=f:read(96) or ""
        f:close()
        local t,msg=line:match("^(%d+) ([A-Z0-9 .-]+)")
        if t and math.abs(os.time()-tonumber(t))<40 then status=msg:sub(1,32) end
    end
    if previous~=status then label:SetText(FText("143  /  "..status));previous=status end
end
LoopInGameThreadWithDelay(350,function()
    local ok,why=pcall(update)
    if not ok and not reported then print("[143 Lite] "..tostring(why)); reported=true end
end)

-- A typo that the file cannot even be read with: the `then` is missing.
local Main = {}

function Main:tick()
    if game.time() > 1
        print("one second")
    end
end

return Main

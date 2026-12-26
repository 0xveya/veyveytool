-- Your own keys for notes, read again when you save this file.
-- Lines that start with -- do nothing: take the -- away to try one.

vim.g.mapleader = " "

-- Leave insert mode without Esc.
-- vim.keymap.set("i", "jk", "<Esc>")

-- Find a note, and search in all of them. Space f f and Space f g are there
-- already.
-- vim.keymap.set("n", "<leader>ff", ":FindNote<CR>")
-- vim.keymap.set("n", "<leader>fg", ":GrepNotes<CR>")

-- H and L go to the ends of the line, also after d, c and y.
-- vim.keymap.set({ "n", "v", "o" }, "H", "^")
-- vim.keymap.set({ "n", "v", "o" }, "L", "$")

-- A function: writes the date where the cursor is.
-- vim.keymap.set("n", "<leader>d", function()
--   vim.api.nvim_put({ os.date("%Y-%m-%d") }, "c", true, true)
-- end)

-- Ticks "- [ ] parry the spin" off, and on again.
-- vim.keymap.set("n", "<leader>x", function()
--   local line = vim.api.nvim_get_current_line()
--   if line:find("%[ %]") then
--     line = line:gsub("%[ %]", "[x]", 1)
--   else
--     line = line:gsub("%[x%]", "[ ]", 1)
--   end
--   vim.api.nvim_set_current_line(line)
-- end)

-- How it works, with what it's now.
-- vim.o.ignorecase = true
-- vim.o.smartcase = true
-- vim.o.shiftwidth = 2
-- vim.o.autoindent = true
-- vim.o.clipboard = "unnamedplus"  -- "" keeps yanks out of the clipboard
-- vim.o.timeoutlen = 1000          -- how long to wait for the rest of a mapping

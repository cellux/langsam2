(do
  (defmacro my-when [cond & body] `(if ,cond (do ,@body)))
  (my-when true 1 2 3))

(let [c (let [`(a b ,x d) (list 'a 'b 'foo 'd)] x)
      r (let [`(a b ,@rest) (list 'a 'b 1 2 3)] rest)]
  (list c r))
